//! The restart-and-lend steps on a fake Windows: pages ticked, a page that reaches Node, Stop and the restart offer, a vanished window.

use std::collections::HashSet;
use std::sync::Arc;

use super::launch::Kind;
use super::launch_tests::*;
use super::manage::*;
use super::proxy::Hub;
use crate::potato::lend::WinInfo;

fn win() -> WinInfo {
    WinInfo { hwnd: 42, pid: 10, title: "Lab".into(), exe: "a.exe".into(), app_name: "Lab".into(), rect: WAS, elevated: false, minimized: false }
}

fn probe() -> FakeProbe {
    let mut p = FakeProbe::default();
    p.exe.insert(10, r"C:\A\a.exe".into());
    p.files.insert(r"C:\A\resources\app.asar".into());
    p
}

fn hub() -> Hub {
    Hub::new(Arc::new(NodeApp { contexts: vec![(1, Some(false))] }), Box::new(|| 0))
}

fn os() -> FakeOs {
    FakeOs::new(OsState { alive: HashSet::from([10]), window: Some((77, 500)), rect: Some(WAS), obeys_place: true, foreground: 5, ..Default::default() })
}

fn never() -> Arc<dyn Fn(&str) -> bool + Send + Sync> {
    Arc::new(|_| false)
}

#[test]
fn the_page_can_ask_what_kind_of_app_a_process_is() {
    let m = Manager::default();
    assert_eq!(m.kind_of(&probe(), 10), Some(Kind::Electron));
    assert_eq!(m.kind_of(&probe(), 11), None);
}

#[test]
fn restart_lists_the_pages_with_the_main_one_first_and_start_lends_only_the_ticked_ones() {
    let m = Manager::default();
    let link = NodeApp { contexts: vec![(1, Some(false))] };
    let prepared = m.prepare(&os(), &probe(), &link, &win()).unwrap();
    assert_eq!(prepared.hwnd, 77);
    assert!(prepared.placed);
    assert!(prepared.pages[0].main && prepared.pages[0].ok);
    let h = hub();
    assert!(m.start(&h, 77, &[], |_| Ok("l1".into()), never()).is_err(), "no page ticked");
    let id = m.start(&h, 77, &["P1".to_string()], |hwnd| { assert_eq!(hwnd, 77); Ok("l1".into()) }, never()).unwrap();
    assert!(h.has_lend(&id));
    assert_eq!(m.views(&h, &["l1".to_string()]).len(), 1);
    // a second start for the same window needs a new restart
    assert!(m.start(&h, 77, &["P1".to_string()], |_| Ok("l2".into()), never()).is_err());
}

#[test]
fn a_page_that_reaches_node_cannot_be_ticked_and_when_all_do_the_app_falls_back_to_a_picture() {
    let m = Manager::default();
    let link = NodeApp { contexts: vec![(1, Some(true))] };
    let f = m.prepare(&os(), &probe(), &link, &win()).unwrap_err();
    assert_eq!(f.code, "NODE_ACCESS");
    assert_eq!(f.hwnd, Some(77));
}

#[test]
fn a_window_that_is_not_a_web_app_is_refused_before_anything_is_closed() {
    let m = Manager::default();
    let mut w = win();
    w.pid = 99;
    let o = os();
    let f = m.prepare(&o, &probe(), &NodeApp { contexts: vec![] }, &w).unwrap_err();
    assert_eq!(f.code, "NOT_A_WEB_APP");
    assert!(o.s.lock().closed.is_empty());
}

#[test]
fn the_offer_names_the_app_by_its_window_title_not_the_exe_s_product_name() {
    let m = Manager::default();
    let h = hub();
    let mut w = win();
    w.title = "Lab App".into();
    w.app_name = "Electron".into();
    m.prepare(&os(), &probe(), &NodeApp { contexts: vec![(1, Some(false))] }, &w).unwrap();
    m.start(&h, 77, &["P1".to_string()], |_| Ok("l1".into()), never()).unwrap();
    assert_eq!(m.stopped(&h, "l1").unwrap().app_name, "Lab App");
}

#[test]
fn stop_cuts_the_bot_off_and_offers_a_restart_that_later_drops() {
    let m = Manager::default();
    let h = hub();
    m.prepare(&os(), &probe(), &NodeApp { contexts: vec![(1, Some(false))] }, &win()).unwrap();
    m.start(&h, 77, &["P1".to_string()], |_| Ok("l1".into()), never()).unwrap();
    let offer = m.stopped(&h, "l1").unwrap();
    assert_eq!(offer.app_name, "Lab");
    assert!(!h.has_lend("l1"));
    assert!(m.stopped(&h, "l1").is_none(), "a second stop offers nothing");
    m.dismiss("l1");
    let o = os();
    assert_eq!(m.restart_now(&o, "l1"), Ok(false));
    assert!(o.s.lock().launched.is_empty(), "Later means nothing was started");
}

#[test]
fn restart_now_starts_the_app_the_plain_way_at_its_current_place() {
    let m = Manager::default();
    let h = hub();
    m.prepare(&os(), &probe(), &NodeApp { contexts: vec![(1, Some(false))] }, &win()).unwrap();
    m.start(&h, 77, &["P1".to_string()], |_| Ok("l1".into()), never()).unwrap();
    m.stopped(&h, "l1").unwrap();
    let o = FakeOs::new(OsState { alive: HashSet::from([500]), window: Some((77, 500)), rect: Some(WAS), obeys_place: true, ..Default::default() });
    assert_eq!(m.restart_now(&o, "l1"), Ok(true));
    let s = o.s.lock();
    assert!(!s.launched[0].args.contains("remote-debugging"));
    assert_eq!(s.placed, vec![WAS]);
}

#[test]
fn a_lend_the_session_dropped_is_stopped_here_too() {
    let m = Manager::default();
    let h = hub();
    m.prepare(&os(), &probe(), &NodeApp { contexts: vec![(1, Some(false))] }, &win()).unwrap();
    m.start(&h, 77, &["P1".to_string()], |_| Ok("l1".into()), never()).unwrap();
    assert!(m.views(&h, &[]).is_empty());
    assert!(!h.has_lend("l1"));
}

#[test]
fn a_page_that_reaches_node_by_the_time_of_start_is_not_lent_and_the_checklist_stays() {
    let m = Manager::default();
    let prepared = m.prepare(&os(), &probe(), &NodeApp { contexts: vec![(1, Some(false))] }, &win()).unwrap();
    let h = Hub::new(Arc::new(NodeApp { contexts: vec![(1, Some(true))] }), Box::new(|| 0));
    let err = m.start(&h, prepared.hwnd, &["P1".to_string()], |_| panic!("nothing is lent"), never()).unwrap_err();
    assert!(err.contains("programs on your PC"), "{err}");
    assert!(m.start(&hub(), prepared.hwnd, &["P1".to_string()], |_| Ok("l1".into()), never()).is_ok(), "the checklist stayed: the person can try again");
}

#[test]
fn a_page_that_reaches_node_leaves_a_way_to_restart_the_app_normally() {
    let m = Manager::default();
    let node = NodeApp { contexts: vec![(1, Some(true))] };
    let o = os();
    let failure = m.prepare(&o, &probe(), &node, &win()).unwrap_err();
    assert_eq!(failure.code, "NODE_ACCESS");
    let hwnd = failure.hwnd.unwrap();
    let offer = m.abandon(hwnd).expect("an offer");
    assert_eq!(offer.app_name, "Lab");
    assert!(m.abandon(hwnd).is_none(), "once");
    assert_eq!(m.restart_now(&o, &offer.id), Ok(true));
}

#[test]
fn restart_now_closes_the_process_recorded_at_the_restart_even_when_no_window_is_found_by_its_file() {
    let m = Manager::default();
    let h = hub();
    m.prepare(&os(), &probe(), &NodeApp { contexts: vec![(1, Some(false))] }, &win()).unwrap();
    m.start(&h, 77, &["P1".to_string()], |_| Ok("l1".into()), never()).unwrap();
    m.stopped(&h, "l1").unwrap();
    // the app runs (pid 500) but the file-name search finds no window for it
    let o = FakeOs::new(OsState { alive: HashSet::from([500]), window: None, rect: Some(WAS), obeys_place: true, ..Default::default() });
    assert_eq!(m.restart_now(&o, "l1"), Ok(true));
    assert!(!o.s.lock().launched.is_empty(), "it was started the plain way");
}
