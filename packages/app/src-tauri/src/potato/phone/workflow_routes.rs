//! Workflows on the phone (Labs switch `potato_workflows_enabled`; off = 404). Reading the list and a run needs `watch`;
//! stopping a run is a control action (the gate's default for a POST). A gate (a Send or Ask card) is answered through the
//! existing `POST /bots/:id/cards/:card/answer`, which needs `answer`: nothing here can answer one.
//!
//! - `GET  /bots/:id/workflows`            the bot's workflows and whether any run is open
//! - `GET  /bots/:id/runs`                 the bot's runs, newest first
//! - `GET  /bots/:id/runs/:run`            one run: path so far, the open step and gate, the next steps, cost
//! - `POST /bots/:id/runs/:run/stop`       stop it

use serde_json::json;

use super::gate::Ctx;
use super::http::{Request, Response};

fn not_found() -> Response {
    Response::error(404, "not_found", "There is no such route.")
}

pub fn route(ctx: &Ctx, req: &Request, seg: &[&str]) -> Response {
    if !crate::potato::labs::workflows_on() {
        return not_found();
    }
    let Some(s) = ctx.env.service() else {
        return Response::error(503, "not_ready", "Potato Bot is not ready yet. Try again in a moment.");
    };
    let fail = |e: crate::potato::store::StoreError| {
        let status = if e.code.contains("NOT_FOUND") { 404 } else { 400 };
        Response::json(status, &json!({ "error": e.code.to_ascii_lowercase(), "message": e.message }))
    };
    match (req.method.as_str(), seg) {
        ("GET", ["bots", id, "workflows"]) => s.workflows_list(id).map_or_else(fail, |v| Response::json(200, &json!({ "workflows": v }))),
        ("GET", ["bots", id, "runs"]) => s.workflow_runs(id).map_or_else(fail, |v| Response::json(200, &json!({ "runs": v }))),
        ("GET", ["bots", id, "runs", run]) => s.workflow_run_view(id, run).map_or_else(fail, |v| Response::json(200, &v)),
        ("POST", ["bots", id, "runs", run, "stop"]) => s.workflow_stop(id, run).map_or_else(fail, |_| {
            ctx.changes.bump();
            Response::json(200, &json!({ "ok": true }))
        }),
        _ => not_found(),
    }
}
