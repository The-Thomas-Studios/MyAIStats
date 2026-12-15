use super::*;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

use crate::pricing::PriceBook;
use crate::tz::Bucketer;

/// Build the plugins in `plugins/` for wasm32-wasip2 once per test run.
pub(crate) fn wasm(name: &str) -> Vec<u8> {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let out = std::process::Command::new(cargo)
            .args(["build", "--release", "--target", "wasm32-wasip2", "--quiet"])
            .current_dir(&root)
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("RUSTFLAGS")
            .output()
            .expect("run cargo");
        assert!(
            out.status.success(),
            "building the test plugins failed (run `rustup target add wasm32-wasip2`):\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        root.join("target/wasm32-wasip2/release")
    });
    fs::read(dir.join(format!("{name}.wasm"))).unwrap()
}

/// 2026-03-20 UTC.
const NOW: i64 = 1_773_964_800_000;

pub(crate) fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plugins/usage.jsonl")
}

struct Env {
    _tmp: tempfile::TempDir,
    data: PathBuf,
    logs: PathBuf,
    db: Db,
    reg: Registry,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let logs = tmp.path().join("logs");
    fs::create_dir_all(&logs).unwrap();
    Env {
        data,
        logs,
        db: Db::open_in_memory().unwrap(),
        reg: Registry::new().unwrap(),
        _tmp: tmp,
    }
}

impl Env {
    fn install(&mut self, name: &str) -> Manifest {
        let m = add(&mut self.reg, &self.db, &self.data, &wasm(name), NOW).unwrap();
        set_enabled(&self.db, &self.data, &m.id, true).unwrap();
        add_folder(&self.db, &m.id, &self.logs).unwrap();
        m
    }

    fn scan(&mut self) -> Vec<SourceDiag> {
        let b = Bucketer::from_name("UTC");
        let prices = PriceBook::new(Vec::new(), Vec::new());
        let cancel = AtomicBool::new(false);
        let ctx = ScanCtx {
            bucketer: &b,
            prices: &prices,
            cancel: &cancel,
            progress: &|_| {},
        };
        scan(&mut self.db, &mut self.reg, &self.data, &ctx, None, NOW).unwrap()
    }

    fn state(&self, id: &str) -> PluginState {
        load_states(&self.db).remove(id).unwrap_or_default()
    }
}

/// (events, input, output, reasoning, cache read, cache write, reported cost, sum of ts) of a
/// source.
fn totals(db: &Db, source: &str) -> (i64, i64, i64, i64, i64, i64, f64, i64) {
    db.conn
        .query_row(
            "SELECT count(*), coalesce(sum(input),0), coalesce(sum(output),0), coalesce(sum(reasoning),0),
                    coalesce(sum(cache_read),0), coalesce(sum(cache_write_5m + cache_write_1h),0),
                    coalesce(sum(cost_reported),0), coalesce(sum(ts),0)
             FROM usage_event WHERE source = ?1",
            [source],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .unwrap()
}

#[test]
fn example_plugin_matches_the_generic_import() {
    // Built-in generic import of the fixture, with the suggested mapping.
    let mut gen_db = Db::open_in_memory().unwrap();
    let cols = crate::import::preview(&fixture()).unwrap().columns;
    let mut mapping = crate::import::suggest(&cols);
    mapping.tool_name = "jsonl".into();
    let b = Bucketer::from_name("UTC");
    let prices = PriceBook::new(Vec::new(), Vec::new());
    crate::import::import_into_db(&mut gen_db, &fixture(), &mapping, &b, &prices).unwrap();
    let want = totals(&gen_db, "custom:jsonl");
    assert_eq!(want.0, 6);

    let mut e = env();
    fs::copy(fixture(), e.logs.join("usage.jsonl")).unwrap();
    let m = e.install("example_jsonl");
    assert_eq!(m.id, "jsonl-usage");
    let diags = e.scan();
    assert!(diags[0].errors.is_empty(), "{:?}", diags[0].errors);
    assert_eq!(totals(&e.db, "plugin:jsonl-usage"), want);
    // Sessions, projects and rollups come out the same too.
    let q = |db: &Db, src: &str| -> (i64, i64, String) {
        db.conn
            .query_row(
                "SELECT (SELECT count(*) FROM session WHERE source = ?1),
                        (SELECT sum(input + output + reasoning + cache_read + cache_write_5m) FROM daily_rollup WHERE source = ?1),
                        (SELECT group_concat(DISTINCT project_path) FROM session WHERE source = ?1)",
                [src],
                |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default())),
            )
            .unwrap()
    };
    assert_eq!(q(&e.db, "plugin:jsonl-usage"), q(&gen_db, "custom:jsonl"));
    let view = list(&e.db, &e.data).unwrap();
    assert_eq!(view[0].events, 6);
    assert_eq!(view[0].files, 1);

    // Nothing changes on a second scan.
    e.scan();
    assert_eq!(totals(&e.db, "plugin:jsonl-usage"), want);
}

#[test]
fn appended_bytes_are_parsed_incrementally_with_the_plugin_state() {
    let mut e = env();
    let text = fs::read_to_string(fixture()).unwrap();
    let file = e.logs.join("usage.jsonl");
    // First half, ending in the middle of a line.
    let cut = text.find("claude-sonnet-4-5").unwrap();
    fs::write(&file, &text[..cut]).unwrap();
    e.install("example_jsonl");
    e.scan();
    assert_eq!(totals(&e.db, "plugin:jsonl-usage").0, 2);
    // The rest arrives.
    let mut f = fs::OpenOptions::new().append(true).open(&file).unwrap();
    std::io::Write::write_all(&mut f, &text.as_bytes()[cut..]).unwrap();
    drop(f);
    e.scan();
    let mut full = env();
    fs::copy(fixture(), full.logs.join("usage.jsonl")).unwrap();
    full.install("example_jsonl");
    full.scan();
    assert_eq!(
        totals(&e.db, "plugin:jsonl-usage"),
        totals(&full.db, "plugin:jsonl-usage")
    );
}

#[test]
fn a_new_plugin_is_disabled_until_enabled() {
    let mut e = env();
    fs::copy(fixture(), e.logs.join("usage.jsonl")).unwrap();
    let m = add(&mut e.reg, &e.db, &e.data, &wasm("example_jsonl"), NOW).unwrap();
    add_folder(&e.db, &m.id, &e.logs).unwrap();
    assert!(!list(&e.db, &e.data).unwrap()[0].enabled);
    assert!(e.scan().is_empty());
    assert_eq!(totals(&e.db, "plugin:jsonl-usage").0, 0);
    // The files on disk are what was added.
    let dir = plugins_dir(&e.data).join("jsonl-usage");
    assert_eq!(
        fs::read(dir.join("plugin.wasm")).unwrap(),
        wasm("example_jsonl")
    );
    let man: Manifest =
        toml::from_str(&fs::read_to_string(dir.join("manifest.toml")).unwrap()).unwrap();
    assert_eq!(man, m);
    assert_eq!(man.globs, ["**/*.jsonl"]);
}

#[test]
fn only_matching_files_in_approved_folders_are_read() {
    let mut e = env();
    fs::create_dir_all(e.logs.join("nested")).unwrap();
    fs::copy(fixture(), e.logs.join("nested/usage.jsonl")).unwrap();
    // Wrong extension: not read.
    fs::copy(fixture(), e.logs.join("usage.txt")).unwrap();
    // A folder that was not approved.
    let other = e._tmp.path().join("other");
    fs::create_dir_all(&other).unwrap();
    fs::copy(fixture(), other.join("more.jsonl")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other, e.logs.join("link")).unwrap();
    e.install("example_jsonl");
    let d = e.scan();
    assert_eq!(d[0].files_seen, 1);
    assert_eq!(totals(&e.db, "plugin:jsonl-usage").0, 6);
}

fn misbehave(cmd: &str) -> (PluginState, Vec<SourceDiag>, i64) {
    let mut e = env();
    fs::write(e.logs.join("a.txt"), format!("{cmd}\n")).unwrap();
    e.install("test_misbehave");
    let started = std::time::Instant::now();
    let d = e.scan();
    assert!(started.elapsed().as_secs() < 30, "{cmd} took too long");
    let n = totals(&e.db, "plugin:misbehave").0;
    (e.state("misbehave"), d, n)
}

#[test]
fn a_looping_plugin_is_stopped_by_the_fuel_limit_and_disabled() {
    let (st, d, n) = misbehave("loop");
    assert!(!st.enabled);
    let err = st.error.unwrap();
    assert!(err.contains("instruction budget"), "{err}");
    assert!(err.contains("a.txt"), "{err}");
    assert_eq!(d[0].errors.len(), 1);
    assert_eq!(n, 0);
}

#[test]
fn traps_memory_and_capabilities_disable_the_plugin() {
    for (cmd, want) in [
        ("trap", "crashed"),
        ("oom", "memory limit"),
        ("env", "crashed"),
        ("clock", "crashed"),
        ("error", "reported an error: cannot read this file"),
    ] {
        let (st, _, n) = misbehave(cmd);
        assert!(!st.enabled, "{cmd}");
        let err = st.error.unwrap_or_default();
        assert!(err.contains(want), "{cmd}: {err}");
        assert_eq!(n, 0, "{cmd}");
    }
}

#[test]
fn malformed_events_are_rejected() {
    for cmd in [
        "bad-model",
        "bad-time",
        "bad-tokens",
        "bad-path",
        "bad-cost",
    ] {
        let (st, _, n) = misbehave(cmd);
        assert!(!st.enabled, "{cmd}");
        assert!(
            st.error.as_deref().unwrap_or("").contains("invalid event"),
            "{cmd}: {:?}",
            st.error
        );
        assert_eq!(n, 0, "{cmd}");
    }
    // The same plugin with valid output works.
    let (st, _, n) = misbehave("fine");
    assert!(st.enabled && st.error.is_none());
    assert_eq!(n, 1);
}

#[test]
fn a_changed_wasm_disables_the_plugin() {
    let mut e = env();
    fs::copy(fixture(), e.logs.join("usage.jsonl")).unwrap();
    e.install("example_jsonl");
    let p = plugins_dir(&e.data).join("jsonl-usage/plugin.wasm");
    let mut bytes = fs::read(&p).unwrap();
    bytes.push(0);
    fs::write(&p, bytes).unwrap();
    e.scan();
    let st = e.state("jsonl-usage");
    assert!(!st.enabled);
    assert!(st.error.unwrap().contains("changed"));
    assert!(set_enabled(&e.db, &e.data, "jsonl-usage", true).is_err());
}

#[test]
fn the_app_works_without_a_plugins_folder() {
    let mut e = env();
    assert!(!plugins_dir(&e.data).exists());
    assert!(list(&e.db, &e.data).unwrap().is_empty());
    assert!(e.scan().is_empty());
    assert!(watch_folders(&e.db).is_empty());
}

#[test]
fn invalid_plugins_are_refused_on_add() {
    let mut e = env();
    assert!(add(&mut e.reg, &e.db, &e.data, b"not wasm", NOW).is_err());
    // A core module (not a component) is refused too.
    let core_module = b"\0asm\x01\0\0\0";
    assert!(add(&mut e.reg, &e.db, &e.data, core_module, NOW).is_err());
    assert!(!plugins_dir(&e.data).exists());
}

#[test]
fn removing_a_plugin_deletes_its_files_and_events() {
    let mut e = env();
    fs::copy(fixture(), e.logs.join("usage.jsonl")).unwrap();
    e.install("example_jsonl");
    e.scan();
    remove(&mut e.db, &e.data, "jsonl-usage").unwrap();
    assert!(!plugins_dir(&e.data).join("jsonl-usage").exists());
    assert_eq!(totals(&e.db, "plugin:jsonl-usage").0, 0);
    assert!(load_states(&e.db).is_empty());
    // The log files themselves are untouched.
    assert_eq!(
        fs::read(e.logs.join("usage.jsonl")).unwrap(),
        fs::read(fixture()).unwrap()
    );
}

#[test]
fn validation_rules() {
    let ok = host::UsageEvent {
        id: "e1".into(),
        timestamp_ms: NOW - 1000,
        model: "gpt-5".into(),
        session_id: Some("s-1".into()),
        project_path: Some("C:\\work\\project-a\\".into()),
        input: 10,
        output: 1,
        reasoning: 0,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        cost_usd: Some(0.5),
    };
    let ev = validate("p1", &ok, NOW).unwrap().unwrap();
    assert_eq!(ev.source, "plugin:p1");
    assert_eq!(ev.dedup_key, "plugin:p1:e1");
    assert_eq!(ev.project_path.as_deref(), Some("C:/work/project-a"));
    let bad = |f: &dyn Fn(&mut host::UsageEvent)| {
        let mut e = ok.clone();
        f(&mut e);
        validate("p1", &e, NOW).is_err()
    };
    assert!(bad(&|e| e.id = String::new()));
    assert!(bad(&|e| e.timestamp_ms = NOW + 3 * 86_400_000));
    assert!(bad(&|e| e.model = "a b".into()));
    assert!(bad(&|e| e.session_id = Some("has space".into())));
    assert!(bad(&|e| e.project_path = Some("relative/path".into())));
    assert!(bad(&|e| e.cost_usd = Some(-1.0)));
    let mut empty = ok.clone();
    (empty.input, empty.output, empty.cost_usd) = (0, 0, None);
    assert!(validate("p1", &empty, NOW).unwrap().is_none());
}
