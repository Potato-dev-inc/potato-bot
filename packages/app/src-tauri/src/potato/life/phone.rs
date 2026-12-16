//! Life notebooks on the phone: `GET /bots/:id/life`, `GET /bots/:id/life/:nb`, `POST .../ops`, `POST .../undo`. The same
//! store calls the PC's screen uses, with the source word `phone`. The abilities are decided in `phone/api.rs` (`need`);
//! this file only answers. Off in Labs: 404, as if the route did not exist.

use serde_json::json;

use super::{labs, store, LifeOp};
use crate::potato::phone::gate::Ctx;
use crate::potato::phone::http::{Request, Response};
use crate::potato::store::StoreError;

fn err(status: u16, code: &str, message: &str) -> Response {
    Response::error(status, code, message)
}

fn life_err(e: StoreError) -> Response {
    let (status, code) = match e.code {
        c if c.contains("NOT_FOUND") => (404, "not_found"),
        c if c.ends_with("ARCHIVED") => (409, "archived"),
        c if c.ends_with("EXISTS") => (409, "exists"),
        c if c.ends_with("NOTHING_TO_UNDO") => (409, "nothing_to_undo"),
        c if c.ends_with("DAMAGED") => (422, "damaged"),
        c if c.ends_with("FULL") || c.ends_with("TOO_LARGE") => (413, "too_large"),
        _ => (400, "bad_request"),
    };
    err(status, code, &e.message)
}

pub fn route(ctx: &Ctx, req: &Request, seg: &[&str]) -> Response {
    if !labs::life_on() {
        return err(404, "not_found", "There is no such route.");
    }
    let Some(service) = ctx.env.service() else {
        return err(503, "not_ready", "Potato Bot is not ready yet. Try again in a moment.");
    };
    let root = service.root();
    let (_, today) = service.life_clock();
    let write = |bot: &str, id: &str, call: &dyn Fn() -> crate::potato::store::StoreResult<super::LifeNotebook>| {
        if !store::is_id(id) {
            return err(404, "not_found", "No notebook has that id.");
        }
        match crate::potato::store::require_bot(root, bot).and_then(|_| call()) {
            Ok(nb) => {
                ctx.changes.bump();
                service.life_changed(bot); // the PC's open screen
                Response::json(200, &json!({ "notebook": nb }))
            }
            Err(e) => life_err(e),
        }
    };
    match (req.method.as_str(), seg) {
        ("GET", ["bots", bot, "life"]) => match crate::potato::store::require_bot(root, bot).and_then(|_| store::list(root, bot, &today)) {
            Ok(list) => Response::json(200, &json!({ "notebooks": list })),
            Err(e) => life_err(e),
        },
        ("GET", ["bots", bot, "life", nb]) => {
            if !store::is_id(nb) {
                return err(404, "not_found", "No notebook has that id.");
            }
            match crate::potato::store::require_bot(root, bot).and_then(|_| store::get(root, bot, nb)) {
                Ok(nb) => Response::json(200, &json!({ "notebook": nb })),
                Err(e) => life_err(e),
            }
        }
        ("POST", ["bots", bot, "life", nb, "ops"]) => match serde_json::from_slice::<LifeOp>(&req.body) {
            Ok(op) => write(bot, nb, &|| store::apply(root, bot, nb, &op, "phone", &today)),
            Err(_) => err(400, "bad_request", "That is not a notebook change this server understands."),
        },
        ("POST", ["bots", bot, "life", nb, "undo"]) => write(bot, nb, &|| store::undo(root, bot, nb)),
        _ => err(404, "not_found", "There is no such route."),
    }
}
