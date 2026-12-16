use super::graph::{self, to_dto, to_text, ArrowDto, GraphDto};
use super::*;

const SHOP: &str = include_str!("fixtures/new-order-or-question.md");

#[test]
fn dto_round_trips_through_json() {
    let wf = parse(SHOP).unwrap();
    let dto = to_dto(&wf);
    let json = serde_json::to_string(&dto).unwrap();
    let back: GraphDto = serde_json::from_str(&json).unwrap();
    assert_eq!(back, dto);
    assert_eq!(to_text(&back).unwrap(), SHOP);
}

#[test]
fn an_unknown_kind_is_refused_not_guessed() {
    let mut dto = to_dto(&parse(SHOP).unwrap());
    dto.nodes[1].kind = "jobb".into();
    let e = to_text(&dto).unwrap_err();
    assert_eq!(e[0].node.as_deref(), Some("Open the order"));
}

#[test]
fn an_error_line_maps_to_its_node() {
    let mut dto = to_dto(&parse(SHOP).unwrap());
    // a loop with no limit on "Is the buyer happy": Still asking goes back to Draft a reply
    let n = dto.nodes.iter_mut().find(|n| n.name == "Is the buyer happy").unwrap();
    n.arrows.iter_mut().find(|a| a.label == "Still asking").unwrap().limit = None;
    let text = to_text(&dto).unwrap();
    let errs = validate(&parse(&text).unwrap());
    assert!(!errs.is_empty());
    let attached = graph::attach(&text, &errs);
    assert!(attached.iter().any(|e| e.node.as_deref() == Some("Is the buyer happy") && e.msg.contains("loop")), "{attached:?}");
    // a new arrow to a missing node fails in parse, still mapped
    let mut dto = to_dto(&parse(SHOP).unwrap());
    dto.nodes[0].arrows.push(ArrowDto { label: "Odd".into(), target: "Nowhere".into(), limit: None });
    let text = to_text(&dto).unwrap();
    let e = parse(&text).unwrap_err();
    assert_eq!(graph::attach(&text, &e)[0].node.as_deref(), Some("What is it"));
}
