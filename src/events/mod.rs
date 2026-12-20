pub mod interaction;
pub mod member;
pub mod message;
pub mod ready;

use std::sync::Arc;

use serenity::all::{
    Context, EventHandler, GuildId, Interaction, Member, Message, Ready, UnavailableGuild, User,
};

use crate::state::AppStateKey;

pub struct Handler;

#[serenity::async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, data_about_bot: Ready) {
        let Some(state) = get_state(&ctx).await else {
            return;
        };
        ready::handle(ctx, state, data_about_bot).await;
    }

    async fn message(&self, ctx: Context, msg: Message) {
        let Some(state) = get_state(&ctx).await else {
            return;
        };
        message::handle(ctx, state, msg).await;
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        let Some(state) = get_state(&ctx).await else {
            return;
        };
        interaction::handle(ctx, state, interaction).await;
    }

    async fn guild_member_addition(&self, ctx: Context, new_member: Member) {
        member::on_join(ctx, new_member).await;
    }

    async fn guild_member_removal(
        &self,
        ctx: Context,
        guild_id: GuildId,
        user: User,
        member_data_if_available: Option<Member>,
    ) {
        member::on_leave(ctx, guild_id, user, member_data_if_available).await;
    }

    async fn guild_delete(
        &self,
        _ctx: Context,
        _incomplete: UnavailableGuild,
        _full: Option<serenity::all::Guild>,
    ) {
    }
}

async fn get_state(ctx: &Context) -> Option<Arc<crate::state::AppState>> {
    ctx.data.read().await.get::<AppStateKey>().cloned()
}
