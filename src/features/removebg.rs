use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use image::codecs::png::PngEncoder;
use image::imageops::{resize, FilterType};
use image::{ColorType, GrayImage, ImageEncoder, Luma};
use ndarray::Array4;
use ort::session::Session;
use ort::value::TensorRef;
use tokio::io::AsyncWriteExt;
use tokio::sync::OnceCell;

const HF_MODEL_URL: &str =
    "https://huggingface.co/onnx-community/BiRefNet_lite-ONNX/resolve/main/onnx/model.onnx";
const HF_MODEL_DATA_URL: &str =
    "https://huggingface.co/onnx-community/BiRefNet_lite-ONNX/resolve/main/onnx/model.onnx_data";

pub struct RemoveBgService {
    http: reqwest::Client,
    model_path: PathBuf,
    resolution: u32,
    session: OnceCell<Arc<Mutex<Session>>>,
}

impl RemoveBgService {
    pub fn new(http: reqwest::Client) -> Self {
        let model_path = std::env::var("BIREFNET_MODEL_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("data/models/birefnet_lite.onnx"));
        let resolution = std::env::var("BIREFNET_RESOLUTION")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(1024);
        Self {
            http,
            model_path,
            resolution,
            session: OnceCell::new(),
        }
    }

    async fn ensure_session(&self) -> anyhow::Result<Arc<Mutex<Session>>> {
        let session = self
            .session
            .get_or_try_init(|| async {
                self.ensure_model_downloaded().await?;
                let model_path = self.model_path.clone();
                let threads = std::thread::available_parallelism()
                    .map(|n| n.get().clamp(1, 4))
                    .unwrap_or(2);
                let session = tokio::task::spawn_blocking(move || -> anyhow::Result<Session> {
                    let env = ort::init().build()?;
                    let session = Session::builder(&env)?
                        .with_intra_threads(threads)
                        .map_err(|e| anyhow::anyhow!("{e}"))?
                        .commit_from_file(&model_path)?;
                    Ok(session)
                })
                .await??;
                Ok::<_, anyhow::Error>(Arc::new(Mutex::new(session)))
            })
            .await?;
        Ok(Arc::clone(session))
    }

    async fn ensure_model_downloaded(&self) -> anyhow::Result<()> {
        if self.model_path.exists() {
            return Ok(());
        }
        if let Some(parent) = self.model_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        println!(
            "[RemoveBG] Model BiRefNet_lite ONNX belum ada, mengunduh ke {}...",
            self.model_path.display()
        );
        download_atomic(&self.http, HF_MODEL_URL, &self.model_path).await?;

        // Some Hugging Face ONNX exports store weights in a sibling `model.onnx_data`.
        let sibling_data = self.model_path.with_file_name("model.onnx_data");
        if !sibling_data.exists() {
            if let Ok(head) = self.http.head(HF_MODEL_DATA_URL).send().await {
                if head.status().is_success() {
                    println!("[RemoveBG] Mengunduh external weights model.onnx_data...");
                    download_atomic(&self.http, HF_MODEL_DATA_URL, &sibling_data).await?;
                }
            }
        }
        println!("[RemoveBG] Model BiRefNet_lite ONNX siap.");
        Ok(())
    }

    pub async fn remove_background(&self, image_bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        let session_mutex = self.ensure_session().await?;
        let resolution = self.resolution;

        // Run CPU-bound preprocess/inference/postprocess off the Tokio worker pool.
        let png = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
            let (orig_rgba, input) = preprocess(&image_bytes, resolution)?;
            let (orig_w, orig_h) = (orig_rgba.width(), orig_rgba.height());

            let mask = {
                let mut guard = session_mutex
                    .lock()
                    .map_err(|_| anyhow::anyhow!("ONNX session lock poisoned"))?;
                let input_val = TensorRef::from_array_view(input.view())?;
                let outputs = guard.run(ort::inputs![input_val])?;
                if outputs.len() == 0 {
                    anyhow::bail!("BiRefNet tidak menghasilkan output tensor");
                }
                let pred = outputs[outputs.len() - 1].try_extract_array::<f32>()?;
                let shape = pred.shape();
                if shape.len() < 2 {
                    anyhow::bail!("Shape output BiRefNet tidak valid: {shape:?}");
                }
                let out_h = shape[shape.len() - 2];
                let out_w = shape[shape.len() - 1];
                let total_px = out_h * out_w;
                let flat = pred.iter().copied().take(total_px);

                let mut mask = GrayImage::new(out_w as u32, out_h as u32);
                for (idx, val) in flat.enumerate() {
                    let x = (idx % out_w) as u32;
                    let y = (idx / out_w) as u32;
                    let prob = sigmoid(val).clamp(0.0, 1.0);
                    mask.put_pixel(x, y, Luma([(prob * 255.0) as u8]));
                }
                mask
            };

            let resized_mask = resize(&mask, orig_w, orig_h, FilterType::Triangle);
            let mut out_img = orig_rgba;
            for (x, y, px) in out_img.enumerate_pixels_mut() {
                px[3] = resized_mask.get_pixel(x, y)[0];
            }
            let mut buf = Vec::new();
            let enc = PngEncoder::new(Cursor::new(&mut buf));
            enc.write_image(out_img.as_raw(), orig_w, orig_h, ColorType::Rgba8.into())?;
            Ok(buf)
        })
        .await??;

        Ok(png)
    }
}

fn preprocess(image_bytes: &[u8], resolution: u32) -> anyhow::Result<(image::RgbaImage, Array4<f32>)> {
    let img = image::load_from_memory(image_bytes)?;
    let rgba = img.to_rgba8();
    let resized = resize(&img.to_rgb8(), resolution, resolution, FilterType::Triangle);
    let mean = [0.485f32, 0.456, 0.406];
    let std = [0.229f32, 0.224, 0.225];
    let res = resolution as usize;
    let mut tensor = Array4::<f32>::zeros((1, 3, res, res));
    for (x, y, p) in resized.enumerate_pixels() {
        let (ux, uy) = (x as usize, y as usize);
        tensor[[0, 0, uy, ux]] = (p[0] as f32 / 255.0 - mean[0]) / std[0];
        tensor[[0, 1, uy, ux]] = (p[1] as f32 / 255.0 - mean[1]) / std[1];
        tensor[[0, 2, uy, ux]] = (p[2] as f32 / 255.0 - mean[2]) / std[2];
    }
    Ok((rgba, tensor))
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

async fn download_atomic(http: &reqwest::Client, url: &str, dest: &Path) -> anyhow::Result<()> {
    let tmp = dest.with_extension("onnx.tmp");
    let res = http.get(url).send().await?;
    if !res.status().is_success() {
        anyhow::bail!("Download gagal ({url}): HTTP {}", res.status());
    }
    let mut file = tokio::fs::File::create(&tmp).await?;
    let mut stream = res.bytes_stream();
    use futures::StreamExt;
    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        file.write_all(&bytes).await?;
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&tmp, dest).await?;
    Ok(())
}
