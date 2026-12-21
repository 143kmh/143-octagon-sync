//! Exercise the actual watcher/scanner against synthetic history files and an
//! in-process desktop API double. Never needs a token, a game or network access.
use super::*;
use serde_json::{json, Value};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicUsize,
};

struct Sandbox(PathBuf);
impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "143-sync-qa-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir_all(path.join("Trainer/Statistics/Normal")).unwrap();
        fs::create_dir_all(path.join("Trainer/Statistics/Ranked")).unwrap();
        Self(path)
    }
    fn board(&self, name: &str) -> PathBuf {
        self.0.join("Trainer/Statistics").join(name)
    }
    fn open(&self) -> HistoryDirs {
        HistoryDirs::open(&self.board("Normal").canonicalize().unwrap()).unwrap()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sample(scores: &[u64]) -> String {
    let n = scores.len();
    json!({"Date":vec!["3/12/2026";n], "Score":scores, "ExtraScore":vec![0;n],
        "Accuracy":vec![75;n], "CriticalRate":vec![0;n], "Damage":vec![10;n],
        "Kills":vec![1;n], "TTK":vec![0;n], "TBK":vec![1;n], "DistanceTraveled":vec![0;n]})
    .to_string()
}
fn write_scores(dir: &Path, name: &str, scores: &[u64]) {
    fs::write(dir.join(name), sample(scores)).unwrap();
}
fn target(name: &str, board: &str, slot: u8) -> Value {
    json!({"board":board,"filename":name,"slot":slot,"revision":1})
}
fn manifest(id: &str, targets: Vec<Value>) -> Value {
    json!({"profile":{"nickname":"Fixture","elo":null,"division":null,"status":"ACTIVE","avatarKey":null},
        "match":{"id":id,"week":1,"state":"LIVE","cutoff":"2099-01-01","opponents":[],"scenarios":[]},
        "targets":targets})
}

struct Mock<'a> {
    snapshots: Vec<Value>,
    calls: Vec<Value>,
    samples: Vec<Value>,
    one_failure: Option<&'static str>,
    manifest_failure_at: Option<usize>,
    receipt: (&'static str, u32),
    forbidden_name: Option<&'static str>,
    ready: &'a Cell<bool>,
}
impl<'a> Mock<'a> {
    fn new(data: Vec<Value>, ready: &'a Cell<bool>) -> Self {
        Self {
            snapshots: data,
            calls: vec![],
            samples: vec![],
            one_failure: None,
            manifest_failure_at: None,
            receipt: ("UNCHANGED", 0),
            forbidden_name: None,
            ready,
        }
    }
}
impl WatchTransport for Mock<'_> {
    fn manifest(&mut self, body: &Value) -> Result<Manifest> {
        let i = self.calls.len().min(self.snapshots.len() - 1);
        self.calls.push(body.clone());
        if self.manifest_failure_at == Some(self.calls.len()) {
            return Err("Connection failed".into());
        }
        Ok(serde_json::from_value(self.snapshots[i].clone())?)
    }
    fn ready_to_observe(&self) -> bool {
        self.ready.get()
    }
    fn observe(&mut self, body: &Value) -> Result<Observation> {
        self.samples.push(body.clone());
        if self
            .forbidden_name
            .is_some_and(|name| body["filename"] == name)
        {
            // Model the 0.2.2 global observation backoff for this iteration.
            self.ready.set(false);
            return Err("HTTP 409 Conflict".into());
        }
        if let Some(e) = self.one_failure.take() {
            return Err(e.into());
        }
        Ok(Observation {
            state: self.receipt.0.into(),
            new_runs: self.receipt.1,
            score: None,
        })
    }
}
fn run_mock(
    dirs: &HistoryDirs,
    mock: &mut Mock<'_>,
    bound: usize,
    mut tick: impl FnMut(usize),
) -> Result<()> {
    run_mock_signals(dirs, mock, bound, &mut tick, |_| {})
}
fn run_mock_signals(
    dirs: &HistoryDirs,
    mock: &mut Mock<'_>,
    bound: usize,
    mut tick: impl FnMut(usize),
    signal: impl FnMut(SyncSignal),
) -> Result<()> {
    let stop = AtomicBool::new(false);
    let ready = mock.ready;
    let mut n = 0;
    watch_with_transport(
        dirs,
        None,
        &stop,
        mock,
        |_| {},
        |_| {},
        signal,
        |s| {
            n += 1;
            tick(n);
            ready.set(true);
            if n >= bound {
                s.store(true, Ordering::Relaxed);
            }
            assert!(n <= bound, "watcher ignored stop");
        },
    )
}

#[test]
fn torn_json_is_not_observed_and_repaired_ranked_file_does_not_contaminate_normal() {
    let tmp = Sandbox::new();
    let dirs = tmp.open();
    let normal = tmp.board("Normal");
    let ranked = tmp.board("Ranked");
    let name = "same.json";
    write_scores(&normal, name, &[101]);
    fs::write(ranked.join(name), "{").unwrap();
    write_scores(&normal, "unlisted.json", &[9999]);
    let ready = Cell::new(true);
    let mut mock = Mock::new(
        vec![manifest(
            "m",
            vec![target(name, "Normal", 1), target(name, "Ranked", 1)],
        )],
        &ready,
    );
    run_mock(&dirs, &mut mock, 6, |n| {
        if n == 2 {
            write_scores(&ranked, name, &[202, 203])
        }
    })
    .unwrap();
    assert_eq!(mock.samples.len(), 2);
    assert_eq!(mock.samples[0]["board"], "Normal");
    assert_eq!(mock.samples[1]["board"], "Ranked");
    for (i, want) in [json!([101]), json!([202, 203])].into_iter().enumerate() {
        let raw: Value = serde_json::from_str(mock.samples[i]["raw"].as_str().unwrap()).unwrap();
        assert_eq!(raw["Score"], want);
        assert_eq!(mock.samples[i]["action"], "observe");
        assert_eq!(mock.samples[i]["filename"], name);
    }
}

#[test]
fn duplicate_v2_manifest_targets_are_deduplicated_without_discarding_other_boards() {
    let tmp = Sandbox::new();
    let dirs = tmp.open();
    let normal = tmp.board("Normal");
    let ranked = tmp.board("Ranked");
    let name = "same.json";
    write_scores(&normal, name, &[101]);
    write_scores(&ranked, name, &[202]);
    fs::write(normal.join("unlisted.json"), sample(&[900])).unwrap();
    let ready = Cell::new(true);
    let mut m = manifest("m", vec![]);
    let normal_target = json!({"scenarioId":"1234","board":"Normal","filename":name,"windowKey":"a".repeat(64)});
    let ranked_target = json!({"scenarioId":"1234","board":"Ranked","filename":name,"windowKey":"a".repeat(64)});
    m["v2Targets"] = json!([normal_target.clone(), normal_target, ranked_target]);
    let mut mock = Mock::new(vec![m], &ready);
    run_mock(&dirs, &mut mock, 8, |n| {
        if n == 3 {
            write_scores(&normal, name, &[101, 120]);
            write_scores(&ranked, name, &[202, 230]);
        }
    })
    .unwrap();
    for (board, expected) in [("Normal", vec![json!([101]), json!([101, 120])]),
                              ("Ranked", vec![json!([202]), json!([202, 230])])] {
        let rows = mock.samples.iter().filter(|b| b["board"] == board).map(|b| {
            assert_eq!(b["scenarioId"], "1234");
            assert_eq!(b["filename"], name);
            assert_eq!(b["action"], "v2Observe");
            let raw: Value = serde_json::from_str(b["raw"].as_str().unwrap()).unwrap();
            raw["Score"].clone()
        }).collect::<Vec<_>>();
        assert_eq!(rows, expected, "{board}");
    }
    assert_eq!(mock.samples.len(), 4);
}

#[test]
fn transient_observation_failure_retries_identical_scoped_snapshot_before_dedup() {
    let tmp = Sandbox::new();
    let dirs = tmp.open();
    write_scores(&tmp.board("Normal"), "retry.json", &[123]);
    let ready = Cell::new(true);
    let mut mock = Mock::new(
        vec![manifest("m", vec![target("retry.json", "Normal", 2)])],
        &ready,
    );
    mock.one_failure = Some("Connection failed");
    run_mock(&dirs, &mut mock, 6, |_| {}).unwrap();
    assert_eq!(mock.samples.len(), 2);
    assert_eq!(mock.samples[0], mock.samples[1]);
    assert_eq!(mock.samples[0]["matchId"], "m");
}

#[test]
fn one_unaccepted_target_must_not_starve_a_healthy_target_on_the_same_card() {
    let tmp = Sandbox::new();
    let dirs = tmp.open();
    let n = tmp.board("Normal");
    for name in ["old.json", "ok.json"] {
        write_scores(&n, name, &[111]);
    }
    let ready = Cell::new(true);
    let mut mock = Mock::new(
        vec![manifest(
            "m",
            vec![
                target("old.json", "Normal", 1),
                target("ok.json", "Normal", 2),
            ],
        )],
        &ready,
    );
    mock.forbidden_name = Some("old.json");
    run_mock(&dirs, &mut mock, 8, |_| {}).unwrap();
    assert!(
        mock.samples.iter().any(|r| r["filename"] == "ok.json"),
        "only the first failing target was retried"
    );
}

#[test]
fn revision_and_expanded_v2_window_require_fresh_evidence_even_when_file_is_unchanged() {
    let tmp = Sandbox::new();
    let dirs = tmp.open();
    write_scores(&tmp.board("Normal"), "sample.json", &[900]);
    let ready = Cell::new(true);
    let mut a = manifest("m", vec![target("sample.json", "Normal", 1)]);
    let mut b = a.clone();
    b["targets"][0]["revision"] = json!(2);
    let mut m = Mock::new(vec![a.clone(), a.clone(), b.clone(), b], &ready);
    run_mock(&dirs, &mut m, 5, |_| {}).unwrap();
    assert_eq!(
        m.samples
            .iter()
            .map(|v| v["revision"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2]
    );
    a["v2Mod"] = a["match"].clone();
    a["targets"] = json!([]);
    a["v2Targets"] = json!([{"scenarioId":"1234","board":"Normal","filename":"sample.json","windowKey":"a".repeat(64)}]);
    let mut b = a.clone();
    b["v2Targets"][0]["windowKey"] = json!("b".repeat(64));
    let mut m = Mock::new(vec![a.clone(), a, b.clone(), b], &ready);
    run_mock(&dirs, &mut m, 5, |_| {}).unwrap();
    assert_eq!(m.samples.len(), 2);
    assert!(m
        .samples
        .iter()
        .all(|v| v["action"] == "v2Observe" && v["scenarioId"] == "1234"));
}

#[test]
fn worker_restart_replays_current_history_once_and_stops_on_revoked_session() {
    let tmp = Sandbox::new();
    let dirs = tmp.open();
    write_scores(&tmp.board("Normal"), "sample.json", &[900]);
    let ready = Cell::new(true);
    let data = vec![manifest("m", vec![target("sample.json", "Normal", 1)])];
    let mut first = Mock::new(data.clone(), &ready);
    run_mock(&dirs, &mut first, 3, |_| {}).unwrap();
    drop(dirs);
    let dirs = tmp.open();
    let mut second = Mock::new(data.clone(), &ready);
    run_mock(&dirs, &mut second, 3, |_| {}).unwrap();
    assert_eq!(first.samples.len(), 1);
    assert_eq!(first.samples, second.samples);
    let mut failed = Mock::new(data, &ready);
    failed.one_failure = Some("HTTP 401 Unauthorized");
    assert!(run_mock(&dirs, &mut failed, 3, |_| {}).is_err());
    assert_eq!(failed.samples.len(), 1);
}

#[test]
fn an_unacknowledged_baseline_is_retried_before_an_append_in_the_same_window() {
    let tmp = Sandbox::new();
    let dirs = tmp.open();
    let n = tmp.board("Normal");
    write_scores(&n, "same.json", &[100]);
    let ready = Cell::new(true);
    let mut mock = Mock::new(
        vec![manifest("m", vec![target("same.json", "Normal", 1)])],
        &ready,
    );
    // Receipt may have been lost before OR after the server stored the baseline.
    // Its idempotent handling of baseline A must precede evidence A+B in either case.
    mock.one_failure = Some("Connection failed");
    run_mock(&dirs, &mut mock, 9, |i| {
        if i == 1 {
            write_scores(&n, "same.json", &[100, 250])
        }
    })
    .unwrap();
    let scores = mock
        .samples
        .iter()
        .map(|b| {
            let raw: Value = serde_json::from_str(b["raw"].as_str().unwrap()).unwrap();
            raw["Score"].clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(scores, [json!([100]), json!([100]), json!([100, 250])]);
}
#[test]
fn ui_distinguishes_confirmed_result_from_unchanged_and_reports_unknown_queue_during_outage() {
    let tmp = Sandbox::new();
    let dirs = tmp.open();
    write_scores(&tmp.board("Normal"), "same.json", &[1]);
    let ready = Cell::new(true);
    let data = vec![manifest("m", vec![target("same.json", "Normal", 1)])];
    let mut m = Mock::new(data.clone(), &ready);
    m.manifest_failure_at = Some(2);
    let mut events = vec![];
    run_mock_signals(&dirs, &mut m, 4, |_| {}, |s| events.push(s)).unwrap();
    assert!(events.contains(&SyncSignal::ConnectionLost));
    assert!(events.contains(&SyncSignal::ConnectionRestored));
    assert!(events.contains(&SyncSignal::Queue { pending: None }));
    assert!(events.contains(&SyncSignal::Queue { pending: Some(0) }));
    assert!(
        !events.contains(&SyncSignal::ResultSent),
        "baseline or unchanged file is not a newly sent result"
    );
    let mut m = Mock::new(data, &ready);
    m.receipt = ("COUNTED", 1);
    let mut events = vec![];
    run_mock_signals(&dirs, &mut m, 4, |_| {}, |s| events.push(s)).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| **e == SyncSignal::ResultSent)
            .count(),
        1
    );
}
