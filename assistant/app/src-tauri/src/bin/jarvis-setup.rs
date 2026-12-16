//! `jarvis-setup`: the parts of installing Jar-vis Desktop that the app itself
//! knows how to do, for the install scripts and for agents.
//!
//! ```text
//! jarvis-setup setup [--data-dir <folder>] [--projects-dir <folder>] [--no-memory]
//! jarvis-setup check [--no-speech]
//! jarvis-setup move-data <new folder>
//! jarvis-setup restore-memory [<backup file>] [--list]
//! jarvis-setup uninstall
//! ```
//!
//! - `setup` is idempotent: data folder and config, memory (Docker), speech models,
//!   and the agents, skills and memory tools in OpenCode's global config.
//! - `check` changes nothing (it may start OpenCode's background service) and
//!   ends with a speech round trip: synthesize a sentence, then transcribe it.
//! - `move-data` copies the data folder, checks the copy and switches to it,
//!   with memory stopped meanwhile. The old folder is left for you to delete.
//! - `restore-memory` replaces memory with a backup from `<data>/db/backups` (the
//!   newest unless one is named), after saving the current memory as a safety backup.
//!   `--list` shows the backups.
//! - `uninstall` undoes what `setup` did outside the data folder: a last memory
//!   backup, the memory containers stopped and removed, and Jar-vis's files taken
//!   out of OpenCode's global config. The data folder, the settings and the app
//!   stay; the uninstall scripts remove the app.
//!
//! Each line starts with OK, FIXED, ACTION NEEDED or INFO, like the install
//! scripts. The exit code is 1 when anything needs action. Quit Jar-vis before
//! `setup` or `move-data`, which write its config.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use jar_vis_lib::backend::opencode::{server::opencode_config_dir, OpenCodeBackend};
use jar_vis_lib::backend::AgentBackend;
use jar_vis_lib::config::{self, Config};
use jar_vis_lib::memory::{self, Status};
use jar_vis_lib::models::ModelManager;
use jar_vis_lib::{datadir, notes_sync, personas, work};

const USAGE: &str = "usage:
  jarvis-setup setup [--data-dir <folder>] [--projects-dir <folder>] [--no-memory]
  jarvis-setup check [--no-speech]
  jarvis-setup move-data <new folder>
  jarvis-setup restore-memory [<backup file>] [--list]
  jarvis-setup uninstall";

#[derive(Default)]
struct Report {
    needs_action: usize,
}

impl Report {
    fn line(&mut self, status: &str, name: &str, detail: impl AsRef<str>) {
        if status == "ACTION NEEDED" {
            self.needs_action += 1;
        }
        let detail = detail.as_ref();
        if detail.is_empty() {
            println!("{status:<14} {name}");
        } else {
            println!("{status:<14} {name} - {detail}");
        }
    }
    fn ok(&mut self, name: &str, detail: impl AsRef<str>) {
        self.line("OK", name, detail);
    }
    fn fixed(&mut self, name: &str, detail: impl AsRef<str>) {
        self.line("FIXED", name, detail);
    }
    fn action(&mut self, name: &str, detail: impl AsRef<str>) {
        self.line("ACTION NEEDED", name, detail);
    }
    fn info(&mut self, name: &str, detail: impl AsRef<str>) {
        self.line("INFO", name, detail);
    }
    fn exit(&self) -> ExitCode {
        if self.needs_action > 0 {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        }
    }
}

struct Args {
    command: String,
    data_dir: Option<PathBuf>,
    projects_dir: Option<PathBuf>,
    target: Option<PathBuf>,
    memory: bool,
    speech: bool,
    list: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut raw = std::env::args().skip(1);
    let command = raw.next().ok_or("no command")?;
    let mut args = Args { command, data_dir: None, projects_dir: None, target: None, memory: true, speech: true, list: false };
    while let Some(arg) = raw.next() {
        match arg.as_str() {
            "--data-dir" => args.data_dir = Some(raw.next().ok_or("--data-dir needs a folder")?.into()),
            "--projects-dir" => args.projects_dir = Some(raw.next().ok_or("--projects-dir needs a folder")?.into()),
            "--no-memory" => args.memory = false,
            "--no-speech" => args.speech = false,
            "--list" => args.list = true,
            other if !other.starts_with("--") && args.target.is_none() => args.target = Some(other.into()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let mut report = Report::default();
    match args.command.as_str() {
        "setup" => setup(&args, &mut report, &runtime),
        "check" => check(&args, &mut report, &runtime),
        "move-data" => match &args.target {
            Some(dest) => move_data(dest, &mut report),
            None => {
                eprintln!("move-data needs the new folder\n{USAGE}");
                return ExitCode::from(2);
            }
        },
        "restore-memory" => restore_memory(&args, &mut report),
        "uninstall" => uninstall(&mut report, &runtime),
        other => {
            eprintln!("unknown command {other}\n{USAGE}");
            return ExitCode::from(2);
        }
    }
    report.exit()
}

/// Paths as the user typed them, without the `\\?\` prefix that canonicalizing adds on Windows.
fn shown(path: &Path) -> String {
    let s = path.to_string_lossy().into_owned();
    s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| shown(&p.canonicalize().unwrap_or_else(|_| p.to_path_buf())).to_lowercase().replace('\\', "/");
    norm(a).trim_end_matches('/') == norm(b).trim_end_matches('/')
}

fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|d| d.join(path)).unwrap_or_else(|_| path.to_path_buf())
    }
}

// ---- setup ------------------------------------------------------------------------

fn setup(args: &Args, report: &mut Report, runtime: &tokio::runtime::Runtime) {
    println!("\n[config] Data folder, projects folder and settings ({})", shown(&config::config_path()));
    let loaded = config::load();
    for warning in &loaded.warnings {
        report.info("config.toml", warning);
    }
    let original = loaded.config.clone();
    let mut cfg = loaded.config;

    // Data folder: the flag, else the one already configured, else the suggestion.
    let wanted = args.data_dir.as_deref().map(absolute);
    match (&wanted, cfg.has_data_dir()) {
        (Some(dir), true) if !same_dir(dir, &cfg.data_dir()) => {
            if let Err(e) = memory::stop(&cfg) {
                report.info("memory", format!("could not stop it before switching: {e:#}"));
            }
            match datadir::use_dir(&cfg, dir) {
                Ok(next) => {
                    report.fixed(
                        "data folder",
                        format!(
                            "switched from {} to {}; the old folder is unchanged (use `move-data` to move its content instead)",
                            shown(&cfg.data_dir()),
                            shown(dir)
                        ),
                    );
                    cfg = next;
                }
                Err(e) => return report.action("data folder", format!("{e:#}")),
            }
        }
        (_, true) => match personas::ensure_data_dir(&cfg.data_dir()) {
            Ok(()) => report.ok("data folder", shown(&cfg.data_dir())),
            Err(e) => return report.action("data folder", format!("{e:#}")),
        },
        (_, false) => {
            let dir = wanted.unwrap_or_else(config::suggested_data_dir);
            match datadir::use_dir(&cfg, &dir) {
                Ok(next) => {
                    report.fixed("data folder", shown(&dir));
                    cfg = next;
                }
                Err(e) => return report.action("data folder", format!("{e:#}; pass --data-dir <folder>")),
            }
        }
    }

    // Projects folder: where new voice sessions start.
    let unset = cfg.opencode.workspace_dir.trim().is_empty();
    let projects = match &args.projects_dir {
        Some(dir) => Some(absolute(dir)),
        None if unset => Some(config::suggested_projects_dir()),
        None => None,
    };
    if let Some(dir) = projects.filter(|d| unset || !same_dir(d, &cfg.workspace_dir())) {
        if !dir.is_dir() {
            return report.action("projects folder", format!("{} does not exist; create it or pass --projects-dir", shown(&dir)));
        }
        cfg.opencode.workspace_dir = shown(&dir);
        report.fixed("projects folder", shown(&dir));
    } else if cfg.workspace_dir().is_dir() {
        report.ok("projects folder", shown(&cfg.workspace_dir()));
    } else {
        return report.action("projects folder", format!("{} does not exist; pass --projects-dir", shown(&cfg.workspace_dir())));
    }

    // Everything the first-run wizard would ask has an answer now.
    if cfg.hotkey.key.trim().is_empty() {
        cfg.hotkey.key = config::default_hotkey().into();
    }
    cfg.wizard_done = true;
    if !args.memory {
        cfg.memory.enabled = false;
    }
    if cfg != original || loaded.created {
        match config::save(&cfg) {
            Ok(()) => report.fixed("config.toml", format!("hotkey {}, memory {}", cfg.hotkey.key, on_off(cfg.memory.enabled))),
            Err(e) => return report.action("config.toml", format!("{e:#}")),
        }
    } else {
        report.ok("config.toml", format!("hotkey {}, memory {}", cfg.hotkey.key, on_off(cfg.memory.enabled)));
    }

    println!("\n[memory] Postgres and the memory service in Docker");
    setup_memory(&cfg, report);

    println!("\n[models] Speech models (checked against their checksums)");
    let models = ModelManager::new(cfg.models_dir());
    for (what, id) in [("speech recognition", cfg.stt.model.clone()), ("voice", cfg.tts.voice.clone())] {
        if models.is_installed(&id) {
            report.ok(what, &id);
            continue;
        }
        println!("  downloading {id}…");
        let last = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let progress = last.clone();
        let result = runtime.block_on(models.download(&id, move |done, total| {
                // A line per 10 %, so logs stay short.
                let step = (done * 10).checked_div(total).unwrap_or(0);
                if step > progress.swap(step, std::sync::atomic::Ordering::SeqCst) {
                    println!("  {}%", step * 10);
                }
            }));
        match result {
            Ok(()) => report.fixed(what, &id),
            Err(e) => report.action(what, format!("{id}: {e:#}; check the network and re-run")),
        }
    }

    println!("\n[opencode] Agents, skills, memory and work tools in OpenCode's global config");
    let target = opencode_config_dir();
    match personas::sync(&cfg, &target) {
        Ok(sync) => {
            let detail = format!("{} (agents: {}; skills: {})", shown(&target), sync.agents.join(", "), sync.skills.join(", "));
            if sync.changed {
                report.fixed("agents and skills", detail);
                runtime.block_on(reload_projects(&cfg, report));
            } else {
                report.ok("agents and skills", detail);
            }
            for warning in sync.warnings {
                report.action("agents and skills", warning);
            }
            let registered = std::fs::read_to_string(target.join("opencode.json")).is_ok_and(|t| t.contains("jarvis_memory"));
            match (cfg.memory.enabled, registered) {
                (true, true) => report.ok("memory tools", "jarvis_memory registered"),
                (true, false) => report.info("memory tools", "registered once memory runs (re-run, or Jar-vis does it when memory starts)"),
                (false, _) => report.info("memory tools", "memory is off"),
            }
            let work_registered = std::fs::read_to_string(target.join("opencode.json")).is_ok_and(|t| t.contains(work::MCP_NAME));
            match (work::server_binary(), work_registered) {
                (Some(bin), true) => report.ok("work tools", format!("{} registered ({})", work::MCP_NAME, shown(&bin))),
                (None, _) => report.action("work tools", "jarvis-work is not installed next to Jar-vis; run the installer"),
                (Some(_), false) => report.action("work tools", "not registered; re-run: jarvis-setup setup"),
            }
        }
        Err(e) => report.action("agents and skills", format!("{e:#}")),
    }

    println!("\n[version] The installed version, for UPDATING.md ({})", shown(&config::installed_path()));
    let commit = config::detect_repo().and_then(|repo| config::checkout_commit(&repo));
    match config::record_installed(commit) {
        Ok(installed) => report.ok("version", describe_installed(&installed)),
        Err(e) => report.action("version", format!("could not write {}: {e:#}", shown(&config::installed_path()))),
    }
}

fn describe_installed(installed: &config::Installed) -> String {
    match &installed.commit {
        Some(commit) => format!("{} (commit {commit})", installed.version),
        None => installed.version.clone(),
    }
}

/// OpenCode caches agents, skills and MCP servers per folder. After a change,
/// reload the projects folder so new voice sessions see it, unless a session is
/// busy there. Other folders pick the change up when OpenCode next loads them.
async fn reload_projects(cfg: &Config, report: &mut Report) {
    let dir = cfg.workspace_dir();
    // Never start the service here: one started from this process would inherit its
    // environment (such as XDG_CONFIG_HOME), and when it is not running it reads the
    // new files once it starts anyway.
    let mut opencode = cfg.opencode.clone();
    opencode.autostart = false;
    let backend = OpenCodeBackend::new(opencode);
    // Right after the installer replaced the app and stopped the work tools, the service can be slow to answer.
    let mut connected = backend.connect().await;
    for _ in 0..3 {
        if connected.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        connected = backend.connect().await;
    }
    if let Err(e) = connected {
        return report.info(
            "OpenCode",
            format!("could not reach it to reload {} ({e:#}); the smoke test reloads it when needed", shown(&dir)),
        );
    }
    match backend.busy_dirs().await {
        Ok(busy) if busy.iter().any(|d| same_dir(d, &dir)) => {
            report.info("OpenCode", format!("a session is busy in {}; it sees the change once OpenCode reloads that folder", shown(&dir)))
        }
        Ok(_) => match backend.reload(&dir).await {
            Ok(()) => report.fixed("OpenCode", format!("reloaded {}", shown(&dir))),
            Err(e) => report.info("OpenCode", format!("could not reload {}: {e:#}", shown(&dir))),
        },
        Err(e) => report.info("OpenCode", format!("could not list busy sessions: {e:#}")),
    }
}

fn on_off(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

fn setup_memory(cfg: &Config, report: &mut Report) {
    if !cfg.memory.enabled {
        // Turned off (for example with --no-memory): containers from an earlier run stop; the data stays.
        let was_running = memory::read_secrets(cfg).as_ref().and_then(memory::health).is_some();
        if was_running {
            return match memory::stop(cfg) {
                Ok(()) => report.fixed("memory", "off; stopped its containers (the data stays in the db folder)"),
                Err(e) => report.action("memory", format!("off, but its containers still run: {e:#}")),
            };
        }
        return report.info("memory", "off (turn it on in Settings → General, then re-run)");
    }
    let progress = |s: Status| {
        if let Status::Starting { detail } = s {
            println!("  {detail}…");
        }
    };
    // A checkout can build the image; that also updates it after `git pull`.
    let status = match config::detect_repo() {
        Some(repo) => memory::install(cfg, &repo, &progress),
        None => memory::ensure_running(cfg, None, &progress),
    };
    memory_line(report, &status);
    if !status.is_running() {
        return;
    }
    // A first index of the notes folder; Jar-vis keeps it current while it runs.
    let Some(secrets) = memory::read_secrets(cfg) else { return };
    match notes_sync::sync(cfg, &secrets) {
        Ok(Some(r)) => {
            let detail = format!("{} in {} searchable through memory", r.indexed, shown(&cfg.notes_dir()));
            if r.uploaded + r.removed > 0 {
                report.fixed("notes", format!("{detail} ({} indexed now, {} removed)", r.uploaded, r.removed));
            } else {
                report.ok("notes", detail);
            }
            if !r.skipped.is_empty() {
                report.info("notes", format!("left out: {}", r.skipped.join(", ")));
            }
        }
        Ok(None) => report.action("notes", "the memory service is too old to index notes; re-run from a Jar-vis checkout"),
        Err(e) => report.action("notes", format!("{e:#}")),
    }
}

fn memory_line(report: &mut Report, status: &Status) {
    match status {
        Status::Running { search } => report.ok("memory", format!("running, {search} search")),
        Status::Off => report.info("memory", "off"),
        Status::NoDocker { detail } => report.action("memory", format!("{detail}; start Docker Desktop and re-run")),
        Status::NoImage => {
            report.action("memory", "the jarvis-knowledge:local image is missing; run this from a Jar-vis checkout")
        }
        Status::Starting { detail } => {
            report.action("memory", format!("{detail}; start Jar-vis or run: jarvis-setup setup"))
        }
        Status::Error { detail } => report.action("memory", detail),
    }
}

// ---- check -----------------------------------------------------------------------

fn check(args: &Args, report: &mut Report, runtime: &tokio::runtime::Runtime) {
    println!("\n[config] {}", shown(&config::config_path()));
    match config::read_installed() {
        Some(installed) if installed.version == config::VERSION => report.ok("version", describe_installed(&installed)),
        Some(installed) => report.info("version", format!("{} installed, this jarvis-setup is {}", describe_installed(&installed), config::VERSION)),
        None => report.info("version", format!("not recorded yet (0.1.0); this jarvis-setup is {}", config::VERSION)),
    }
    if !config::config_path().is_file() {
        return report.action("config.toml", "missing; run: jarvis-setup setup");
    }
    let loaded = config::load();
    let cfg = loaded.config;
    for warning in &loaded.warnings {
        report.action("config.toml", warning);
    }
    if !cfg.has_data_dir() || !cfg.wizard_done {
        report.action("config.toml", "setup is not finished; run: jarvis-setup setup");
    } else {
        report.ok("config.toml", format!("hotkey {}", cfg.hotkey.key));
    }
    let data = cfg.data_dir();
    if cfg.has_data_dir() && ["notes", "agents", "skills", "models/stt", "models/tts"].iter().all(|d| data.join(d).is_dir()) {
        report.ok("data folder", shown(&data));
    } else {
        report.action("data folder", format!("{} is missing parts; run: jarvis-setup setup", shown(&data)));
    }
    if cfg.workspace_dir().is_dir() {
        report.ok("projects folder", shown(&cfg.workspace_dir()));
    } else {
        report.action("projects folder", format!("{} does not exist", shown(&cfg.workspace_dir())));
    }

    println!("\n[memory]");
    let status = memory::status(&cfg);
    memory_line(report, &status);
    if let (true, Some(secrets)) = (status.is_running(), memory::read_secrets(&cfg)) {
        match notes_sync::pending(&cfg, &secrets) {
            Ok(Some((total, 0))) => report.ok("notes", format!("{total} indexed for memory search")),
            // Jar-vis indexes new and changed notes within a minute while it runs.
            Ok(Some((total, waiting))) => {
                report.info("notes", format!("{} of {total} indexed; Jar-vis indexes the rest while it runs", total - waiting))
            }
            Ok(None) => report.action("notes", "the memory service is too old to index notes; re-run the installer"),
            Err(e) => report.action("notes", format!("{e:#}")),
        }
    }

    println!("\n[models]");
    let models = ModelManager::new(cfg.models_dir());
    for (what, id) in [("speech recognition", &cfg.stt.model), ("voice", &cfg.tts.voice)] {
        if models.is_installed(id) {
            report.ok(what, id);
        } else {
            report.action(what, format!("{id} is not installed; run: jarvis-setup setup"));
        }
    }

    println!("\n[opencode]");
    let target = opencode_config_dir();
    if target.join("agents").join(format!("{}.md", personas::AGENT)).is_file() {
        report.ok("agent file", shown(&target.join("agents").join(format!("{}.md", personas::AGENT))));
    } else {
        report.action("agent file", format!("{} is not in {}; run: jarvis-setup setup", personas::AGENT, shown(&target.join("agents"))));
    }
    runtime.block_on(check_opencode(&cfg, status.is_running(), report));

    if args.speech {
        println!("\n[speech] Say a sentence with the voice, then transcribe it");
        speech_round_trip(&cfg, &models, report);
    }
}

/// Reload `dir` in OpenCode unless a session is busy there. True when it was reloaded.
async fn reload_if_idle(backend: &OpenCodeBackend, dir: &Path) -> anyhow::Result<bool> {
    if backend.busy_dirs().await?.iter().any(|d| same_dir(d, dir)) {
        return Ok(false);
    }
    backend.reload(dir).await?;
    Ok(true)
}

async fn check_opencode(cfg: &Config, memory_running: bool, report: &mut Report) {
    let backend = OpenCodeBackend::new(cfg.opencode.clone());
    match backend.connect().await {
        Ok(info) => {
            report.ok("OpenCode", format!("{} at {}", info.version, info.url));
            let dir = cfg.workspace_dir();
            let listed = |agents: &[String]| agents.iter().any(|a| a == personas::AGENT);
            match backend.list_agents(&dir).await {
                Ok(agents) if listed(&agents) => report.ok("agent", format!("{} is listed for {}", personas::AGENT, shown(&dir))),
                // OpenCode still has the folder as it was before setup changed the agent files: reload it, unless a
                // session is working there.
                Ok(agents) => match reload_if_idle(&backend, &dir).await {
                    Ok(true) => match backend.list_agents(&dir).await {
                        Ok(after) if listed(&after) => report.fixed(
                            "agent",
                            format!("reloaded {}; {} is listed now", shown(&dir), personas::AGENT),
                        ),
                        Ok(after) => report.action(
                            "agent",
                            format!("{} is not listed (found: {}); restart OpenCode's service", personas::AGENT, after.join(", ")),
                        ),
                        Err(e) => report.action("agent", format!("{e:#}")),
                    },
                    Ok(false) => report.action(
                        "agent",
                        format!(
                            "{} is not listed (found: {}) and a session is busy in {}; re-run when it is done",
                            personas::AGENT,
                            agents.join(", "),
                            shown(&dir)
                        ),
                    ),
                    Err(e) => report.action("agent", format!("{} is not listed; could not reload: {e:#}", personas::AGENT)),
                },
                Err(e) => report.action("agent", format!("{e:#}")),
            }
            // The installer stops running work tools to replace their file; OpenCode then marks them failed.
            match backend.reconnect_failed_mcp(work::MCP_NAME).await {
                Ok(fixed) if !fixed.is_empty() => {
                    report.fixed("work tools", format!("started again in {} folder(s) OpenCode had loaded", fixed.len()))
                }
                Ok(_) => {}
                Err(e) => report.info("work tools", format!("could not check the loaded folders: {e:#}")),
            }
            // Right after OpenCode reloads, a server shows "pending" while it connects.
            let ours = |name: &str| name == memory::MCP_NAME || name == work::MCP_NAME;
            let mut listed = backend.list_mcp(&dir).await;
            for _ in 0..8 {
                let pending = listed.as_ref().is_ok_and(|s| s.iter().any(|(name, state)| ours(name) && state == "pending"));
                if !pending {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                listed = backend.list_mcp(&dir).await;
            }
            if cfg.memory.enabled {
                match &listed {
                    Ok(servers) => match servers.iter().find(|(name, _)| name == memory::MCP_NAME) {
                        // OpenCode keeps saying "connected" for a while after the service stops.
                        Some((_, state)) if state == "connected" && !memory_running => {
                            report.info("memory tools", "jarvis_memory registered; it works again once memory runs")
                        }
                        Some((_, state)) if state == "connected" => report.ok("memory tools", "jarvis_memory connected"),
                        Some((_, state)) => report.action("memory tools", format!("jarvis_memory is {state}; check memory above")),
                        None => report.action("memory tools", "jarvis_memory is not registered; run: jarvis-setup setup"),
                    },
                    Err(e) => report.action("memory tools", format!("{e:#}")),
                }
            }
            check_openchamber(report);
            match &listed {
                Ok(servers) => match servers.iter().find(|(name, _)| name == work::MCP_NAME) {
                    Some((_, state)) if state == "connected" => report.ok("work tools", "jarvis_work connected"),
                    Some((_, state)) => report.action("work tools", format!("jarvis_work is {state}; run: jarvis-setup setup")),
                    None if work::server_binary().is_none() => {
                        report.action("work tools", "jarvis-work is not installed next to Jar-vis; run the installer")
                    }
                    None => report.action("work tools", "jarvis_work is not registered; run: jarvis-setup setup"),
                },
                Err(e) => report.action("work tools", format!("{e:#}")),
            }
        }
        Err(e) => report.action("OpenCode", format!("{e:#}; install OpenCode 2.x and run: opencode auth login")),
    }
}

/// OpenChamber shows Jarvis's work live only when it uses the same OpenCode service. Reported, never changed:
/// it is the user's own app.
fn check_openchamber(report: &mut Report) {
    let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()) else { return };
    let settings = home.join(".config").join("openchamber").join("settings.json");
    let Ok(text) = std::fs::read_to_string(&settings) else { return };
    let shared = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("useGlobalOpenCodeService").and_then(serde_json::Value::as_bool))
        .unwrap_or(false);
    if shared {
        report.ok("OpenChamber", "uses the shared OpenCode service, so Jarvis's work shows live there");
    } else {
        report.info(
            "OpenChamber",
            format!(
                "runs its own OpenCode server; to see Jarvis's work live, set \"useGlobalOpenCodeService\": true in {} and restart OpenChamber",
                shown(&settings)
            ),
        );
    }
}

#[cfg(all(feature = "tts-sherpa", any(feature = "stt-sherpa", feature = "stt-whisper")))]
fn speech_round_trip(cfg: &Config, models: &ModelManager, report: &mut Report) {
    use jar_vis_lib::audio::resample;
    use jar_vis_lib::stt::SttService;
    use jar_vis_lib::tts::sherpa::SherpaEngine;
    use jar_vis_lib::tts::TtsEngine;

    const SENTENCE: &str = "Start a new session and check the build.";
    let (Ok(voice), Ok(model)) = (models.voice(&cfg.tts.voice), models.stt_path(&cfg.stt.model)) else {
        return report.action("speech", "the models are missing; see above");
    };
    let mut tts = SherpaEngine::default();
    let started = std::time::Instant::now();
    let audio = tts.load(&voice).and_then(|_| tts.synthesize(SENTENCE, 1.0));
    let (samples, rate) = match audio {
        Ok(a) => a,
        Err(e) => return report.action("voice", format!("{e:#}")),
    };
    report.ok("voice", format!("{:.1} s of speech in {:.1} s", samples.len() as f32 / rate as f32, started.elapsed().as_secs_f32()));
    let stt = SttService::default();
    let started = std::time::Instant::now();
    let text = resample::to_16k(&samples, rate).and_then(|pcm| stt.transcribe(&model, &pcm, &cfg.stt.vocabulary));
    match text {
        Ok(text) if text.to_lowercase().contains("session") && text.to_lowercase().contains("build") => {
            report.ok("speech recognition", format!("\"{}\" in {:.1} s (including loading)", text.trim(), started.elapsed().as_secs_f32()))
        }
        Ok(text) => report.action("speech recognition", format!("heard \"{}\" instead of \"{SENTENCE}\"", text.trim())),
        Err(e) => report.action("speech recognition", format!("{e:#}")),
    }
}

#[cfg(not(all(feature = "tts-sherpa", any(feature = "stt-sherpa", feature = "stt-whisper"))))]
fn speech_round_trip(_: &Config, _: &ModelManager, report: &mut Report) {
    report.info("speech", "this build has no speech engines");
}

// ---- move-data ----------------------------------------------------------------------

fn move_data(dest: &Path, report: &mut Report) {
    let dest = absolute(dest);
    let cfg = config::load().config;
    if !cfg.has_data_dir() {
        return report.action("data folder", "none is configured yet; run: jarvis-setup setup");
    }
    let memory_was_on = cfg.memory.enabled && memory::paths(&cfg).compose.exists();
    // The database must be stopped before its files are copied.
    if let Err(e) = memory::stop(&cfg) {
        return report.action("memory", format!("could not stop it: {e:#}"));
    }
    let (next, stats) = match datadir::move_to(&cfg, &dest) {
        Ok(moved) => moved,
        Err(e) => {
            report.action("data folder", format!("{e:#}"));
            if memory_was_on {
                memory_line(report, &memory::ensure_running(&cfg, config::detect_repo().as_deref(), &|_| {}));
            }
            return;
        }
    };
    if let Err(e) = config::save(&next) {
        return report.action("config.toml", format!("{e:#}; the copy is in {}, the old folder still in use", shown(&dest)));
    }
    report.fixed(
        "data folder",
        format!("copied {} files ({:.1} MB) to {} and switched to it", stats.files, stats.bytes as f64 / 1e6, shown(&dest)),
    );
    if memory_was_on {
        memory_line(report, &memory::ensure_running(&next, config::detect_repo().as_deref(), &|_| {}));
    }
    match personas::sync(&next, &opencode_config_dir()) {
        Ok(_) => report.ok("agents and skills", "updated with the new paths"),
        Err(e) => report.action("agents and skills", format!("{e:#}")),
    }
    report.info(
        "old folder",
        format!(
            "{} is unchanged; delete it once Jar-vis works. If Docker Desktop later reports a missing shared folder, choose \"Remove from configuration\"",
            shown(&cfg.data_dir())
        ),
    );
}

// ---- restore-memory ------------------------------------------------------------------

fn restore_memory(args: &Args, report: &mut Report) {
    let cfg = config::load().config;
    if !cfg.memory.enabled || !cfg.has_data_dir() {
        return report.action("memory", "memory is off; turn it on and run: jarvis-setup setup");
    }
    let backups = memory::backups(&cfg);
    if args.list {
        if backups.is_empty() {
            report.info("backups", format!("none yet in {}", shown(&memory::paths(&cfg).backups)));
        }
        for file in backups.iter().rev() {
            let size = file.metadata().map(|m| m.len()).unwrap_or(0);
            report.info("backup", format!("{} ({:.1} KB)", shown(file), size as f64 / 1024.0));
        }
        return;
    }
    let file = match (&args.target, backups.last()) {
        (Some(file), _) => absolute(file),
        (None, Some(newest)) => newest.clone(),
        (None, None) => return report.action("backup", format!("there are no backups in {}", shown(&memory::paths(&cfg).backups))),
    };
    println!("\n[memory] Restoring {}", shown(&file));
    match memory::restore(&cfg, &file) {
        Ok(r) => {
            report.fixed("memory", format!("restored {} facts and {} notes from {}", r.facts, r.notes, shown(&file)));
            report.info("undo", format!("the memory from before is in {}; restore that file to undo", shown(&r.safety_backup)));
        }
        Err(e) => return report.action("memory", format!("{e:#}")),
    }
    // The backup's copy of the notes may be older than the folder.
    if let Some(secrets) = memory::read_secrets(&cfg) {
        match notes_sync::sync(&cfg, &secrets) {
            Ok(Some(r)) => report.ok("notes", format!("{} indexed from {} ({} updated, {} removed)", r.indexed, shown(&cfg.notes_dir()), r.uploaded, r.removed)),
            Ok(None) => {}
            Err(e) => report.action("notes", format!("{e:#}; Jar-vis re-indexes them while it runs")),
        }
    }
}

fn uninstall(report: &mut Report, runtime: &tokio::runtime::Runtime) {
    let cfg = config::load().config;

    println!("\n[memory] A last backup, then stop and remove the containers");
    if cfg.has_data_dir() && memory::paths(&cfg).compose.exists() {
        let db = memory::paths(&cfg).db;
        if memory::status(&cfg).is_running() {
            match memory::backup_now(&cfg, "before-uninstall") {
                Ok(file) => report.ok("memory backup", shown(&file)),
                Err(e) => report.info("memory backup", format!("could not save one: {e:#}; the database itself stays in {}", shown(&db))),
            }
        }
        if let Some(why) = memory::docker_down() {
            // The containers restart with Docker unless they are removed.
            report.action("memory", format!("{why}; start Docker Desktop and re-run, or its containers start again with Docker"));
        } else if !memory::has_containers(&cfg) {
            report.ok("memory", format!("no containers; the database stays in {}", shown(&db)));
        } else {
            match memory::stop(&cfg) {
                Ok(()) => report.fixed("memory", format!("containers removed; the database stays in {}", shown(&db))),
                Err(e) => report.action("memory", format!("{e:#}; run `docker compose down` in {}", shown(&db))),
            }
        }
    } else {
        report.ok("memory", "was never set up");
    }

    println!("\n[opencode] Jar-vis's agents, skills and memory tools in OpenCode's global config");
    let target = opencode_config_dir();
    match personas::unsync(&target) {
        Ok(r) => {
            if r.removed > 0 {
                report.fixed("OpenCode", format!("removed {} files from {}", r.removed, shown(&target)));
                runtime.block_on(reload_projects(&cfg, report));
            } else {
                report.ok("OpenCode", format!("no Jar-vis files in {}", shown(&target)));
            }
            for file in r.kept {
                report.info("kept", format!("{} was edited after Jar-vis wrote it; delete it if you no longer want it", shown(&file)));
            }
        }
        Err(e) => report.action("OpenCode", format!("{e:#}")),
    }

    println!("\n[kept] Left for you to keep or delete");
    if cfg.has_data_dir() {
        report.info("data folder", format!("{} (notes, memory and its backups, models)", shown(&cfg.data_dir())));
    }
    if let Some(dir) = config::config_path().parent() {
        report.info("settings", shown(dir));
    }
    report.info("Docker", "to free the space: docker image rm jarvis-knowledge:local pgvector/pgvector:pg17; docker volume rm jarvis-memory_embed-cache");
}
