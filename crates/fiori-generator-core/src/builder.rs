use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use fiori_pack::PackedAppSpec;
use serde::{Deserialize, Serialize};

use crate::GeneratorError;
use crate::packer::{has_runtime_stubs, pack_generated_project};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum BuildBackend {
    #[default]
    Auto,
    InstantPack,
    CargoCompile,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolchainStatus {
    pub cargo_version: Option<String>,
    pub cargo_bin: Option<PathBuf>,
    pub rustup_bin: Option<PathBuf>,
    pub trunk_bin: Option<PathBuf>,
    pub has_windows_gnu_target: bool,
    pub has_windows_msvc_target: bool,
    pub has_wasm_target: bool,
    pub has_mingw_gcc: bool,
    pub has_mingw_strip: bool,
    pub trunk_version: Option<String>,
    pub wasm_bindgen_version: Option<String>,
}

impl ToolchainStatus {
    pub fn detect() -> Self {
        let cargo_bin = resolve_tool("cargo");
        let rustup_bin = resolve_tool("rustup");
        let trunk_bin = resolve_tool("trunk");
        let wasm_bindgen_bin = resolve_tool("wasm-bindgen");

        let cargo_version = cargo_bin
            .as_deref()
            .and_then(|b| command_stdout_path(b, &["--version"]));
        let targets = rustup_bin
            .as_deref()
            .and_then(|b| command_stdout_path(b, &["target", "list", "--installed"]))
            .unwrap_or_default();
        let has_windows_gnu_target = targets.lines().any(|l| l.trim() == "x86_64-pc-windows-gnu");
        let has_windows_msvc_target = targets
            .lines()
            .any(|l| l.trim() == "x86_64-pc-windows-msvc");
        let has_wasm_target = targets
            .lines()
            .any(|l| l.trim() == "wasm32-unknown-unknown");
        let has_mingw_gcc = resolve_tool("x86_64-w64-mingw32-gcc")
            .as_deref()
            .and_then(|b| command_stdout_path(b, &["--version"]))
            .is_some();
        let has_mingw_strip = resolve_tool("x86_64-w64-mingw32-strip")
            .as_deref()
            .and_then(|b| command_stdout_path(b, &["--version"]))
            .is_some();
        let trunk_version = trunk_bin
            .as_deref()
            .and_then(|b| command_stdout_path(b, &["--version"]));
        let wasm_bindgen_version = wasm_bindgen_bin
            .as_deref()
            .and_then(|b| command_stdout_path(b, &["--version"]));

        Self {
            cargo_version,
            cargo_bin,
            rustup_bin,
            trunk_bin,
            has_windows_gnu_target,
            has_windows_msvc_target,
            has_wasm_target,
            has_mingw_gcc,
            has_mingw_strip,
            trunk_version,
            wasm_bindgen_version,
        }
    }

    pub fn can_build_windows_exe(&self) -> bool {
        if cfg!(windows) {
            self.cargo_version.is_some()
        } else {
            self.cargo_version.is_some() && self.has_windows_gnu_target && self.has_mingw_gcc
        }
    }

    pub fn can_build_wasm(&self) -> bool {
        self.cargo_version.is_some() && self.has_wasm_target && self.trunk_version.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub project_dir: PathBuf,
    pub package_name: String,
    pub target_cache_dir: Option<PathBuf>,
    pub build_native: bool,
    pub build_windows_exe: bool,
    pub build_wasm: bool,
    pub release_mode: bool,
    pub backend: BuildBackend,
    pub packed_spec: Option<PackedAppSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildOutcome {
    pub native_bin_path: Option<PathBuf>,
    pub windows_exe_path: Option<PathBuf>,
    pub wasm_dist_dir: Option<PathBuf>,
}

pub fn run_generated_tests<F: FnMut(&str)>(
    project_dir: &Path,
    target_cache_dir: Option<&Path>,
    mut on_log: F,
) -> Result<(), GeneratorError> {
    let tc = ToolchainStatus::detect();
    let cargo_bin = tc.cargo_bin.as_deref().ok_or_else(|| {
        GeneratorError::BuildFailed(
            "cargo was not found in PATH or %USERPROFILE%\\.cargo\\bin".to_owned(),
        )
    })?;
    let args = vec!["test"];
    on_log(&format!("$ cargo test (in {})", project_dir.display()));
    run_streaming(project_dir, cargo_bin, &args, target_cache_dir, &mut on_log)
}

pub fn install_rustup_windows<F: FnMut(&str)>(mut on_log: F) -> Result<(), GeneratorError> {
    on_log("Downloading official Rustup installer (https://win.rustup.rs/x86_64)...");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()?;
    let bytes = client
        .get("https://win.rustup.rs/x86_64")
        .send()?
        .error_for_status()?
        .bytes()?;

    let installer = std::env::temp_dir().join("rustup-init.exe");
    fs::write(&installer, &bytes)?;
    on_log(&format!(
        "Running {} -y --default-toolchain stable --profile minimal ...",
        installer.display()
    ));
    let work_dir = installer
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    let args = [
        "-y",
        "--default-toolchain",
        "stable",
        "--profile",
        "minimal",
    ];
    run_streaming(&work_dir, &installer, &args, None, &mut on_log)?;
    on_log("Rustup toolchain installation finished!");
    Ok(())
}

pub fn build_generated_project<F: FnMut(&str)>(
    opts: &BuildOptions,
    mut on_log: F,
) -> Result<BuildOutcome, GeneratorError> {
    let tc = ToolchainStatus::detect();

    match opts.backend {
        BuildBackend::InstantPack => {
            let spec = opts.packed_spec.as_ref().ok_or_else(|| {
                GeneratorError::MissingArtifact(
                    "InstantPack requested without PackedAppSpec".to_owned(),
                )
            })?;
            return pack_generated_project(
                spec,
                &opts.project_dir,
                &opts.package_name,
                opts.build_windows_exe,
                opts.build_wasm,
                &mut on_log,
            );
        }
        BuildBackend::Auto => {
            let need_win_missing = opts.build_windows_exe && !tc.can_build_windows_exe();
            let need_wasm_missing = opts.build_wasm && !tc.can_build_wasm();
            if (need_win_missing || need_wasm_missing)
                && has_runtime_stubs()
                && let Some(spec) = &opts.packed_spec
            {
                on_log(
                    "Local cargo/trunk toolchain incomplete; using embedded ⚡ Instant Standalone Pack.",
                );
                let mut packed_out = pack_generated_project(
                    spec,
                    &opts.project_dir,
                    &opts.package_name,
                    opts.build_windows_exe && need_win_missing,
                    opts.build_wasm && need_wasm_missing,
                    &mut on_log,
                )?;
                let compile_win = opts.build_windows_exe && !need_win_missing;
                let compile_wasm = opts.build_wasm && !need_wasm_missing;
                if opts.build_native || compile_win || compile_wasm {
                    let cargo_opts = BuildOptions {
                        build_windows_exe: compile_win,
                        build_wasm: compile_wasm,
                        backend: BuildBackend::CargoCompile,
                        ..opts.clone()
                    };
                    let compiled = compile_with_cargo(&tc, &cargo_opts, &mut on_log)?;
                    if packed_out.native_bin_path.is_none() {
                        packed_out.native_bin_path = compiled.native_bin_path;
                    }
                    if packed_out.windows_exe_path.is_none() {
                        packed_out.windows_exe_path = compiled.windows_exe_path;
                    }
                    if packed_out.wasm_dist_dir.is_none() {
                        packed_out.wasm_dist_dir = compiled.wasm_dist_dir;
                    }
                }
                return Ok(packed_out);
            }
        }
        BuildBackend::CargoCompile => {}
    }

    match compile_with_cargo(&tc, opts, &mut on_log) {
        Ok(out) => Ok(out),
        Err(err)
            if opts.backend == BuildBackend::Auto
                && has_runtime_stubs()
                && opts.packed_spec.is_some()
                && (opts.build_windows_exe || opts.build_wasm) =>
        {
            on_log(&format!(
                "Cargo compilation hit an environment error ({err}); falling back to ⚡ Instant Standalone Pack..."
            ));
            pack_generated_project(
                opts.packed_spec.as_ref().expect("checked"),
                &opts.project_dir,
                &opts.package_name,
                opts.build_windows_exe,
                opts.build_wasm,
                &mut on_log,
            )
        }
        Err(err) => Err(err),
    }
}

fn compile_with_cargo<F: FnMut(&str)>(
    tc: &ToolchainStatus,
    opts: &BuildOptions,
    on_log: &mut F,
) -> Result<BuildOutcome, GeneratorError> {
    let mut outcome = BuildOutcome::default();
    let dist_dir = opts.project_dir.join("dist");
    fs::create_dir_all(&dist_dir)?;

    let target_root = opts
        .target_cache_dir
        .clone()
        .unwrap_or_else(|| opts.project_dir.join("target"));
    let profile_dir = if opts.release_mode {
        "release"
    } else {
        "debug"
    };

    if opts.build_native {
        let cargo_bin = tc
            .cargo_bin
            .as_deref()
            .ok_or_else(|| GeneratorError::BuildFailed("cargo executable not found".to_owned()))?;
        let mut args = vec!["build"];
        if opts.release_mode {
            args.push("--release");
        }
        on_log(&format!("$ cargo {} (native)", args.join(" ")));
        run_streaming(
            &opts.project_dir,
            cargo_bin,
            &args,
            opts.target_cache_dir.as_deref(),
            on_log,
        )?;
        let bin_name = if cfg!(windows) {
            format!("{}.exe", opts.package_name)
        } else {
            opts.package_name.clone()
        };
        let built = target_root.join(profile_dir).join(&bin_name);
        let dest = dist_dir.join(&bin_name);
        if built.exists() {
            fs::copy(&built, &dest)?;
            on_log(&format!("Copied native binary to {}", dest.display()));
            outcome.native_bin_path = Some(dest);
        }
    }

    if opts.build_windows_exe {
        let cargo_bin = tc
            .cargo_bin
            .as_deref()
            .ok_or_else(|| GeneratorError::BuildFailed("cargo executable not found".to_owned()))?;
        let mut args = vec!["build"];
        if opts.release_mode {
            args.push("--release");
        }
        if !cfg!(windows) {
            args.push("--target");
            args.push("x86_64-pc-windows-gnu");
        }
        on_log(&format!("$ cargo {} (Windows .exe)", args.join(" ")));
        run_streaming(
            &opts.project_dir,
            cargo_bin,
            &args,
            opts.target_cache_dir.as_deref(),
            on_log,
        )?;

        let exe_name = format!("{}.exe", opts.package_name);
        let built = if cfg!(windows) {
            target_root.join(profile_dir).join(&exe_name)
        } else {
            target_root
                .join("x86_64-pc-windows-gnu")
                .join(profile_dir)
                .join(&exe_name)
        };
        if !built.exists() {
            return Err(GeneratorError::BuildFailed(format!(
                "expected Windows executable at {} was not produced",
                built.display()
            )));
        }

        let dest = dist_dir.join(&exe_name);
        fs::copy(&built, &dest)?;
        if !cfg!(windows)
            && let Some(strip_bin) = resolve_tool("x86_64-w64-mingw32-strip")
        {
            let dest_str = dest.to_string_lossy().into_owned();
            on_log(&format!("$ x86_64-w64-mingw32-strip {}", dest.display()));
            let _ = run_streaming(
                &opts.project_dir,
                &strip_bin,
                &[dest_str.as_str()],
                None,
                on_log,
            );
        }
        on_log(&format!("Packaged single Windows .exe: {}", dest.display()));
        outcome.windows_exe_path = Some(dest);
    }

    if opts.build_wasm {
        let trunk_bin = tc
            .trunk_bin
            .as_deref()
            .ok_or_else(|| GeneratorError::BuildFailed("trunk executable not found".to_owned()))?;
        let args: Vec<&str> = if opts.release_mode {
            vec!["build", "--release"]
        } else {
            vec!["build"]
        };
        on_log(&format!("$ trunk {} (WASM bundle)", args.join(" ")));
        run_streaming(
            &opts.project_dir,
            trunk_bin,
            &args,
            opts.target_cache_dir.as_deref(),
            on_log,
        )?;
        let wasm_dir = opts.project_dir.join("dist").join("wasm");
        if !wasm_dir.exists() {
            return Err(GeneratorError::BuildFailed(format!(
                "expected Trunk WASM dist folder at {} was not produced",
                wasm_dir.display()
            )));
        }
        on_log(&format!(
            "Packaged WebAssembly bundle: {}",
            wasm_dir.display()
        ));
        outcome.wasm_dist_dir = Some(wasm_dir);
    }

    Ok(outcome)
}

fn candidate_cargo_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(cargo_home) = std::env::var_os("CARGO_HOME") {
        let p = PathBuf::from(cargo_home).join("bin");
        if p.is_dir() {
            dirs.push(p);
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(profile).join(".cargo").join("bin");
        if p.is_dir() && !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let p = PathBuf::from(home).join(".cargo").join("bin");
        if p.is_dir() && !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

fn resolve_tool(name: &str) -> Option<PathBuf> {
    let exe_name = if cfg!(windows) && !name.ends_with(".exe") {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };

    for cargo_bin in candidate_cargo_bin_dirs() {
        let cand = cargo_bin.join(&exe_name);
        if cand.is_file() {
            return Some(cand);
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(&exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn augmented_path_env() -> Option<OsString> {
    let mut all_dirs = candidate_cargo_bin_dirs();
    if let Some(existing) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&existing) {
            if !all_dirs.contains(&p) {
                all_dirs.push(p);
            }
        }
    }
    std::env::join_paths(all_dirs).ok()
}

fn configure_child(cmd: &mut Command) {
    if let Some(path) = augmented_path_env() {
        cmd.env("PATH", path);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
}

fn command_stdout_path(bin: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.args(args);
    configure_child(&mut cmd);
    let out = cmd.output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        None
    }
}

fn run_streaming<F: FnMut(&str)>(
    cwd: &Path,
    bin: &Path,
    args: &[&str],
    target_cache_dir: Option<&Path>,
    on_log: &mut F,
) -> Result<(), GeneratorError> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_child(&mut cmd);
    if let Some(cache) = target_cache_dir {
        cmd.env("CARGO_TARGET_DIR", cache);
    }

    let mut child = cmd.spawn().map_err(|e| {
        GeneratorError::BuildFailed(format!("failed to start '{}': {e}", bin.display()))
    })?;

    let (tx, rx) = mpsc::channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        let tx_out = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let _ = tx_out.send(line);
            }
        });
    }
    if let Some(stderr) = child.stderr.take() {
        let tx_err = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = tx_err.send(line);
            }
        });
    }
    drop(tx);

    while let Ok(line) = rx.recv() {
        on_log(&line);
    }

    let status = child.wait()?;
    if !status.success() {
        return Err(GeneratorError::BuildFailed(format!(
            "`{} {}` exited with status {status}",
            bin.display(),
            args.join(" ")
        )));
    }
    Ok(())
}
