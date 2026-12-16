//! `GET /today`: the Today desk of the phone home (helper cards, what finished, the close note). Needs `watch`; it only reads.

use super::gate::Ctx;
use super::http::{Request, Response};

pub fn route(ctx: &Ctx, _req: &Request, _seg: &[&str]) -> Response {
    if !(crate::potato::labs::life_on() || crate::potato::labs::watch_on()) {
        return Response::error(404, "not_found", "There is no such route.");
    }
    let Some(s) = ctx.env.service() else {
        return Response::error(503, "not_ready", "Potato Bot is not ready yet. Try again in a moment.");
    };
    let mut v = s.today_view(ctx.env.now_ms() as i64, ctx.env.groups_on());
    v["rev"] = serde_json::json!(ctx.changes.rev());
    Response::json(200, &v)
}
