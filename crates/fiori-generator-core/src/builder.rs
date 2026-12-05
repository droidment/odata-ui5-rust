use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

use serde::{Deserialize, Serialize};

use crate::GeneratorError;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolchainStatus {
    pub cargo_version: Option<String>,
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
        let cargo_version = command_stdout("cargo", &["--version"]);
        let targets =
            command_stdout("rustup", &["target", "list", "--installed"]).unwrap_or_default();
        let has_windows_gnu_target = targets.lines().any(|l| l.trim() == "x86_64-pc-windows-gnu");
        let has_windows_msvc_target = targets
            .lines()
            .any(|l| l.trim() == "x86_64-pc-windows-msvc");
        let has_wasm_target = targets
            .lines()
            .any(|l| l.trim() == "wasm32-unknown-unknown");
        let has_mingw_gcc = command_stdout("x86_64-w64-mingw32-gcc", &["--version"]).is_some();
        let has_mingw_strip = command_stdout("x86_64-w64-mingw32-strip", &["--version"]).is_some();
        let trunk_version = command_stdout("trunk", &["--version"]);
        let wasm_bindgen_version = command_stdout("wasm-bindgen", &["--version"]);

        Self {
            cargo_version,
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
    let args = vec!["test"];
    on_log(&format!("$ cargo test (in {})", project_dir.display()));
    run_streaming(project_dir, "cargo", &args, target_cache_dir, &mut on_log)
}

pub fn build_generated_project<F: FnMut(&str)>(
    opts: &BuildOptions,
    mut on_log: F,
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
        let mut args = vec!["build"];
        if opts.release_mode {
            args.push("--release");
        }
        on_log(&format!("$ cargo {} (native)", args.join(" ")));
        run_streaming(
            &opts.project_dir,
            "cargo",
            &args,
            opts.target_cache_dir.as_deref(),
            &mut on_log,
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
            "cargo",
            &args,
            opts.target_cache_dir.as_deref(),
            &mut on_log,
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
        if !cfg!(windows) && command_stdout("x86_64-w64-mingw32-strip", &["--version"]).is_some() {
            let dest_str = dest.to_string_lossy().into_owned();
            on_log(&format!("$ x86_64-w64-mingw32-strip {}", dest.display()));
            let _ = run_streaming(
                &opts.project_dir,
                "x86_64-w64-mingw32-strip",
                &[dest_str.as_str()],
                None,
                &mut on_log,
            );
        }
        on_log(&format!("Packaged single Windows .exe: {}", dest.display()));
        outcome.windows_exe_path = Some(dest);
    }

    if opts.build_wasm {
        let args: Vec<&str> = if opts.release_mode {
            vec!["build", "--release"]
        } else {
            vec!["build"]
        };
        on_log(&format!("$ trunk {} (WASM bundle)", args.join(" ")));
        run_streaming(
            &opts.project_dir,
            "trunk",
            &args,
            opts.target_cache_dir.as_deref(),
            &mut on_log,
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

fn command_stdout(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        None
    }
}

fn run_streaming<F: FnMut(&str)>(
    cwd: &Path,
    bin: &str,
    args: &[&str],
    target_cache_dir: Option<&Path>,
    on_log: &mut F,
) -> Result<(), GeneratorError> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cache) = target_cache_dir {
        cmd.env("CARGO_TARGET_DIR", cache);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| GeneratorError::BuildFailed(format!("failed to start '{bin}': {e}")))?;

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
            "`{bin} {}` exited with status {status}",
            args.join(" ")
        )));
    }
    Ok(())
}
