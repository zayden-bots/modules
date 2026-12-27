use serenity::all::Http;
use zayden_app::applications::Slot;
use zayden_app::state::AppState;
use zayden_core::EventCtx;

#[derive(Clone, Copy)]
pub struct Bot<'a> {
    pub http: &'a Http,
    pub app: &'a AppState,
    pub slot: Slot,
}

impl<'a> From<&'a EventCtx<'_>> for Bot<'a> {
    fn from(cx: &'a EventCtx<'_>) -> Self {
        Self { http: &cx.ctx.http, app: &cx.app, slot: cx.me.slot }
    }
}
