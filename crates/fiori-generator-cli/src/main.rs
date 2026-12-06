use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fiori_generator_core::builder::{
    BuildBackend, BuildOptions, ToolchainStatus, build_generated_project, run_generated_tests,
};
use fiori_generator_core::catalog::export_sample_custom_zip;
use fiori_generator_core::codegen::{
    GenerateOptions, generate_rust_project, generated_project_readme,
};
use fiori_generator_core::gemini::{
    GeminiConfig, deterministic_defaults, enhance_app_with_gemini, synthesize_fiori_metadata_xml,
};
use fiori_generator_core::inspector::{
    ArtifactOverrides, ArtifactRequirement, ArtifactStatus, InspectionReport, SourceKind,
    inspect_source,
};
use fiori_generator_core::packer::{build_packed_app_spec, bundle_runtime_stubs_zip};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return Ok(());
    }

    let sub = args[0].as_str();
    let rest = &args[1..];
    match sub {
        "export-sample-zip" => {
            let out_zip = rest
                .first()
                .map(PathBuf::from)
                .ok_or("usage: fiori-generator-cli export-sample-zip <OUT_ZIP>")?;
            let path = export_sample_custom_zip(&out_zip)?;
            println!("Exported sample custom SAPUI5 bundle to {}", path.display());
        }
        "bundle-stubs" => {
            let mut exe_path: Option<PathBuf> = None;
            let mut wasm_dir: Option<PathBuf> = None;
            let mut out_zip: Option<PathBuf> = None;
            let mut i = 0usize;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--exe" => {
                        i += 1;
                        exe_path = rest.get(i).map(PathBuf::from);
                    }
                    "--wasm-dir" => {
                        i += 1;
                        wasm_dir = rest.get(i).map(PathBuf::from);
                    }
                    "--out" => {
                        i += 1;
                        out_zip = rest.get(i).map(PathBuf::from);
                    }
                    other => return Err(format!("unknown bundle-stubs flag '{other}'").into()),
                }
                i += 1;
            }
            let exe = exe_path.ok_or("bundle-stubs requires --exe <RUNNER_EXE>")?;
            let wasm = wasm_dir.ok_or("bundle-stubs requires --wasm-dir <WASM_DIST>")?;
            let out = out_zip.ok_or("bundle-stubs requires --out <OUT_ZIP>")?;
            let bundled = bundle_runtime_stubs_zip(&exe, &wasm, &out)?;
            println!("Bundled runtime stubs archive to {}", bundled.display());
        }
        "inspect" => {
            let opts = CliArgs::parse(rest)?;
            let source = opts.resolve_source()?;
            let mut overrides = opts.to_overrides()?;
            overrides.gemini_api_key_supplied = !opts.resolve_api_key().is_empty();
            let report = inspect_source(&source, &overrides)?;
            print_report(&report);
        }
        "generate" => {
            run_generate(rest)?;
        }
        other => {
            return Err(format!(
                "unknown subcommand '{other}' (expected inspect | export-sample-zip | bundle-stubs | generate)"
            )
            .into());
        }
    }
    Ok(())
}

fn run_generate(rest: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let opts = CliArgs::parse(rest)?;
    let out_dir = opts
        .out_dir
        .clone()
        .ok_or("missing required '--out <DIR>' output folder")?;
    let source = opts.resolve_source()?;
    let mut overrides = opts.to_overrides()?;
    let mut api_key = opts.resolve_api_key();
    overrides.gemini_api_key_supplied = !api_key.is_empty();

    let mut report = inspect_source(&source, &overrides)?;
    print_report(&report);

    if opts.synthesize_metadata && overrides.metadata_xml.is_none() && !report.has_all_required() {
        if api_key.is_empty() {
            return Err(
                "--synthesize-metadata requires --api-key or GEMINI_API_KEY env var".into(),
            );
        }
        println!(
            "Synthesizing missing OData $metadata via Google Gemini ({})...",
            opts.model
        );
        let cfg = GeminiConfig {
            api_key: api_key.clone(),
            model: opts.model.clone(),
        };
        let app_ref = match &source {
            SourceKind::FioriLibrary { reference } => reference.clone(),
            _ => report.app_title.clone(),
        };
        let xml = synthesize_fiori_metadata_xml(
            &cfg,
            &app_ref,
            opts.rules_prompt.as_deref().unwrap_or(""),
        )?;
        overrides.metadata_xml = Some(xml);
        overrides.metadata_synthesized_by_llm = true;
        report = inspect_source(&source, &overrides)?;
    }

    if !opts.non_interactive {
        prompt_missing_interactively(
            &mut report,
            &source,
            &mut overrides,
            &mut api_key,
            &opts.model,
        )?;
    }

    if !report.has_all_required() {
        let missing: Vec<String> = report
            .missing_required()
            .into_iter()
            .map(|s| format!("{} ({})", s.label, s.prompt_hint))
            .collect();
        return Err(format!("missing required artifacts: {}", missing.join("; ")).into());
    }

    let mut enhancement = deterministic_defaults(&report, overrides.seed_json.as_deref());
    let rules_prompt = opts.rules_prompt.as_deref().map(str::trim).unwrap_or("");
    if !api_key.is_empty() && !rules_prompt.is_empty() {
        println!("Enhancing button/data rules & seed records via Google Gemini...");
        let cfg = GeminiConfig {
            api_key: api_key.clone(),
            model: opts.model.clone(),
        };
        match enhance_app_with_gemini(&cfg, &report, rules_prompt, enhancement.clone()) {
            Ok(enhanced) => enhancement = enhanced,
            Err(err) => {
                eprintln!("warning: Gemini enhancement fell back to offline defaults ({err})")
            }
        }
    }

    let generated = generate_rust_project(
        &report,
        &enhancement,
        &GenerateOptions {
            output_dir: out_dir.clone(),
            package_name: opts.package_name.clone(),
            service_url_override: overrides.odata_service_url.clone(),
        },
    )?;

    let readme = generated_project_readme(&generated, &generated.output_dir);
    fs::write(generated.output_dir.join("README.md"), readme)?;

    println!(
        "\nGenerated Rust Fiori crate '{}' in {} ({} fields, {} actions)",
        generated.package_name,
        generated.output_dir.display(),
        generated.field_count,
        generated.action_count
    );

    let toolchain = ToolchainStatus::detect();
    if opts.test_generated {
        if toolchain.cargo_version.is_some() || opts.backend == BuildBackend::CargoCompile {
            run_generated_tests(
                &generated.output_dir,
                opts.target_cache.as_deref(),
                |line| {
                    println!("{line}");
                },
            )?;
        } else {
            println!("Skipping cargo test (local cargo not found; using Instant Standalone Pack).");
        }
    }

    if opts.build_exe || opts.build_native || opts.build_wasm {
        println!(
            "Toolchain: cargo={}, win-gnu={}, mingw-gcc={}, wasm={}, trunk={}",
            toolchain.cargo_version.as_deref().unwrap_or("missing"),
            toolchain.has_windows_gnu_target,
            toolchain.has_mingw_gcc,
            toolchain.has_wasm_target,
            toolchain.trunk_version.as_deref().unwrap_or("missing"),
        );

        let packed_spec = build_packed_app_spec(
            &report,
            &enhancement,
            overrides.odata_service_url.as_deref(),
        )?;

        let outcome = build_generated_project(
            &BuildOptions {
                project_dir: generated.output_dir.clone(),
                package_name: generated.package_name.clone(),
                target_cache_dir: opts.target_cache.clone(),
                build_native: opts.build_native,
                build_windows_exe: opts.build_exe,
                build_wasm: opts.build_wasm,
                release_mode: opts.release,
                backend: opts.backend,
                packed_spec: Some(packed_spec),
            },
            |line| println!("{line}"),
        )?;

        if let Some(exe) = outcome.windows_exe_path {
            println!("WINDOWS_EXE={}", exe.display());
        }
        if let Some(native) = outcome.native_bin_path {
            println!("NATIVE_BIN={}", native.display());
        }
        if let Some(wasm) = outcome.wasm_dist_dir {
            println!("WASM_DIST={}", wasm.display());
        }
    }

    Ok(())
}

fn prompt_missing_interactively(
    report: &mut InspectionReport,
    source: &SourceKind,
    overrides: &mut ArtifactOverrides,
    api_key: &mut String,
    model: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if !report.has_all_required() {
        println!("\nRequired $metadata XML is missing.");
        if api_key.is_empty() {
            let input_key = prompt_line(
                "Optional Google Gemini API key (needed to synthesize $metadata, or press Enter to supply a file path): ",
            )?;
            if !input_key.is_empty() {
                *api_key = input_key;
                overrides.gemini_api_key_supplied = true;
            }
        }
        let meta_ans = prompt_line(
            "Enter path to $metadata.xml file OR type 'gemini' to synthesize starter CSDL: ",
        )?;
        if meta_ans.eq_ignore_ascii_case("gemini") {
            let notes = prompt_line("Optional entity/domain notes for Gemini: ")?;
            let cfg = GeminiConfig {
                api_key: api_key.clone(),
                model: model.to_owned(),
            };
            let app_ref = match source {
                SourceKind::FioriLibrary { reference } => reference.as_str(),
                _ => report.app_title.as_str(),
            };
            let xml = synthesize_fiori_metadata_xml(&cfg, app_ref, &notes)?;
            overrides.metadata_xml = Some(xml);
            overrides.metadata_synthesized_by_llm = true;
            *report = inspect_source(source, overrides)?;
        } else if !meta_ans.is_empty() {
            overrides.metadata_xml = Some(fs::read_to_string(Path::new(&meta_ans))?);
            *report = inspect_source(source, overrides)?;
        }
    }

    let missing_url = report
        .slots
        .iter()
        .any(|s| s.key == "service_url" && s.status == ArtifactStatus::Missing);
    if missing_url {
        let url = prompt_line("Optional live SAP OData URL (Enter to keep default / Demo Seed): ")?;
        if !url.is_empty() {
            overrides.odata_service_url = Some(url);
            *report = inspect_source(source, overrides)?;
        }
    }

    Ok(())
}

fn prompt_line(prompt: &str) -> Result<String, io::Error> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn print_report(report: &InspectionReport) {
    println!("=== Inspection Report ===");
    println!("Title        : {}", report.app_title);
    println!("App ID       : {}", report.app_id);
    println!("OData Ver    : {}", report.odata_version);
    println!(
        "Entity Set   : {}",
        report
            .primary_entity_set
            .as_deref()
            .unwrap_or("<unresolved>")
    );
    println!("Service URL  : {}", report.service_url);
    if let Some(ent) = report.primary_entity() {
        println!(
            "Typed Model  : {} fields, {} columns, {} filters, {} actions",
            ent.all_fields.len(),
            ent.list.columns.len(),
            ent.list.selection_fields.len(),
            ent.list.actions.len()
        );
    }
    println!("\nArtifact Checklist:");
    for slot in &report.slots {
        let req = match slot.requirement {
            ArtifactRequirement::Required => "REQ",
            ArtifactRequirement::Recommended => "REC",
            ArtifactRequirement::Optional => "OPT",
        };
        let status = match slot.status {
            ArtifactStatus::Present => "PRESENT",
            ArtifactStatus::UserProvided => "USER   ",
            ArtifactStatus::SynthesizedByLlm => "GEMINI ",
            ArtifactStatus::Missing => "MISSING",
        };
        println!("  [{req}][{status}] {:<40} - {}", slot.label, slot.detail);
    }
}

#[derive(Default)]
struct CliArgs {
    fiori: Option<String>,
    zip: Option<PathBuf>,
    dir: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    metadata_path: Option<PathBuf>,
    annotations_path: Option<PathBuf>,
    seed_path: Option<PathBuf>,
    service_url: Option<String>,
    title: Option<String>,
    entity_set: Option<String>,
    package_name: Option<String>,
    api_key: Option<String>,
    model: String,
    rules_prompt: Option<String>,
    synthesize_metadata: bool,
    build_exe: bool,
    build_native: bool,
    build_wasm: bool,
    release: bool,
    test_generated: bool,
    target_cache: Option<PathBuf>,
    backend: BuildBackend,
    non_interactive: bool,
}

impl CliArgs {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut parsed = Self {
            model: "gemini-2.5-flash".to_owned(),
            ..Default::default()
        };
        let mut idx = 0usize;
        while idx < args.len() {
            let flag = args[idx].as_str();
            let next_val = |i: &mut usize| -> Result<String, String> {
                *i += 1;
                args.get(*i)
                    .cloned()
                    .ok_or_else(|| format!("flag '{flag}' expects a value"))
            };
            match flag {
                "--fiori" => parsed.fiori = Some(next_val(&mut idx)?),
                "--zip" => parsed.zip = Some(PathBuf::from(next_val(&mut idx)?)),
                "--dir" => parsed.dir = Some(PathBuf::from(next_val(&mut idx)?)),
                "--out" => parsed.out_dir = Some(PathBuf::from(next_val(&mut idx)?)),
                "--metadata" => parsed.metadata_path = Some(PathBuf::from(next_val(&mut idx)?)),
                "--annotations" => {
                    parsed.annotations_path = Some(PathBuf::from(next_val(&mut idx)?))
                }
                "--seed" => parsed.seed_path = Some(PathBuf::from(next_val(&mut idx)?)),
                "--service-url" => parsed.service_url = Some(next_val(&mut idx)?),
                "--title" => parsed.title = Some(next_val(&mut idx)?),
                "--entity-set" => parsed.entity_set = Some(next_val(&mut idx)?),
                "--package-name" => parsed.package_name = Some(next_val(&mut idx)?),
                "--api-key" => parsed.api_key = Some(next_val(&mut idx)?),
                "--model" => parsed.model = next_val(&mut idx)?,
                "--rules-prompt" => parsed.rules_prompt = Some(next_val(&mut idx)?),
                "--target-cache" => parsed.target_cache = Some(PathBuf::from(next_val(&mut idx)?)),
                "--backend" => {
                    let v = next_val(&mut idx)?;
                    parsed.backend = match v.to_ascii_lowercase().as_str() {
                        "auto" => BuildBackend::Auto,
                        "pack" | "instant" => BuildBackend::InstantPack,
                        "cargo" | "compile" => BuildBackend::CargoCompile,
                        _ => {
                            return Err(format!(
                                "invalid --backend '{v}' (expected auto | pack | cargo)"
                            ));
                        }
                    };
                }
                "--synthesize-metadata" => parsed.synthesize_metadata = true,
                "--exe" => parsed.build_exe = true,
                "--native" => parsed.build_native = true,
                "--wasm" => parsed.build_wasm = true,
                "--release" => parsed.release = true,
                "--test-generated" => parsed.test_generated = true,
                "--non-interactive" => parsed.non_interactive = true,
                other => return Err(format!("unknown flag '{other}'")),
            }
            idx += 1;
        }
        Ok(parsed)
    }

    fn resolve_source(&self) -> Result<SourceKind, String> {
        if let Some(ref r) = self.fiori {
            Ok(SourceKind::FioriLibrary {
                reference: r.clone(),
            })
        } else if let Some(ref p) = self.zip {
            Ok(SourceKind::CustomZip { path: p.clone() })
        } else if let Some(ref p) = self.dir {
            Ok(SourceKind::CustomDir { path: p.clone() })
        } else {
            Err("specify one source: --fiori <ID|URL>, --zip <FILE>, or --dir <FOLDER>".to_owned())
        }
    }

    fn resolve_api_key(&self) -> String {
        if let Some(ref k) = self.api_key {
            return k.trim().to_owned();
        }
        env::var("GEMINI_API_KEY")
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    fn to_overrides(&self) -> Result<ArtifactOverrides, io::Error> {
        let metadata_xml = self
            .metadata_path
            .as_deref()
            .map(fs::read_to_string)
            .transpose()?;
        let annotation_xml = self
            .annotations_path
            .as_deref()
            .map(fs::read_to_string)
            .transpose()?;
        let seed_json = self
            .seed_path
            .as_deref()
            .map(fs::read_to_string)
            .transpose()?;
        Ok(ArtifactOverrides {
            metadata_xml,
            metadata_synthesized_by_llm: false,
            annotation_xml,
            odata_service_url: self.service_url.clone(),
            seed_json,
            app_title: self.title.clone(),
            primary_entity_set: self.entity_set.clone(),
            gemini_api_key_supplied: !self.resolve_api_key().is_empty(),
            custom_rules_prompt: self.rules_prompt.clone(),
        })
    }
}

fn print_usage() {
    println!(
        "Rust Fiori Generator CLI

USAGE:
  fiori-generator-cli inspect (--fiori <REF> | --zip <PATH> | --dir <PATH>) [--metadata <FILE>] [--annotations <FILE>]
  fiori-generator-cli export-sample-zip <OUT_ZIP>
  fiori-generator-cli bundle-stubs --exe <RUNNER_EXE> --wasm-dir <WASM_DIST> --out <OUT_ZIP>
  fiori-generator-cli generate (--fiori <REF> | --zip <PATH> | --dir <PATH>) --out <DIR>
      [--metadata <FILE>] [--annotations <FILE>] [--seed <FILE>]
      [--service-url <URL>] [--title <TITLE>] [--entity-set <NAME>] [--package-name <PKG>]
      [--api-key <KEY>] [--model <MODEL>] [--rules-prompt <TEXT>] [--synthesize-metadata]
      [--backend <auto|pack|cargo>] [--exe] [--native] [--wasm] [--release] [--test-generated] [--target-cache <DIR>]
      [--non-interactive]
"
    );
}
