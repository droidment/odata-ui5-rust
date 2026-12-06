import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  Archive,
  ArrowLeft,
  ArrowRight,
  CheckCircle2,
  Download,
  FileCode2,
  FolderOpen,
  Layers,
  Loader2,
  Moon,
  Play,
  RefreshCw,
  Rocket,
  Search,
  Sparkles,
  Sun,
  Upload,
  Zap,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Separator } from "@/components/ui/separator";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/lib/utils";
import type {
  ArtifactSlot,
  BootstrapInfo,
  GenerateResult,
  InspectionView,
  RuleEnhancementSpec,
} from "@/types";

type WizardStep = 0 | 1 | 2 | 3;
type SourceMode = "fiori" | "zip" | "dir";
type BuildBackend = "InstantPack" | "Auto" | "CargoCompile";

const STEPS = [
  { id: 0 as WizardStep, title: "Source Selection", desc: "Fiori ID or SAPUI5 .zip" },
  { id: 1 as WizardStep, title: "Artifact Checklist", desc: "$metadata & overrides" },
  { id: 2 as WizardStep, title: "Gemini & Rules", desc: "LLM key & data rules" },
  { id: 3 as WizardStep, title: "Build .exe & Web", desc: "Instant pack or Cargo" },
];

export default function App() {
  const [step, setStep] = useState<WizardStep>(0);
  const [darkMode, setDarkMode] = useState(false);
  const [boot, setBoot] = useState<BootstrapInfo | null>(null);
  const [statusMessage, setStatusMessage] = useState(
    "Select a SAP Fiori Library app or upload a custom SAPUI5 .zip to begin."
  );
  const [busyLabel, setBusyLabel] = useState<string | null>(null);

  // Step 1: Source
  const [sourceMode, setSourceMode] = useState<SourceMode>("fiori");
  const [fioriRef, setFioriRef] = useState("F0842A");
  const [zipPath, setZipPath] = useState("");
  const [dirPath, setDirPath] = useState("");

  // Step 2: Inspection & Artifacts
  const [inspection, setInspection] = useState<InspectionView | null>(null);
  const [metadataPath, setMetadataPath] = useState<string | null>(null);
  const [metadataXmlOverride, setMetadataXmlOverride] = useState<string | null>(null);
  const [metadataSynthesized, setMetadataSynthesized] = useState(false);
  const [annotationsPath, setAnnotationsPath] = useState<string | null>(null);
  const [seedPath, setSeedPath] = useState<string | null>(null);
  const [appTitle, setAppTitle] = useState("");
  const [serviceUrl, setServiceUrl] = useState("");
  const [entitySet, setEntitySet] = useState("");
  const [metadataNotes, setMetadataNotes] = useState("");

  // Step 3: Gemini & Rules
  const [apiKey, setApiKey] = useState("");
  const [geminiModel, setGeminiModel] = useState("gemini-2.5-flash");
  const [rulesPrompt, setRulesPrompt] = useState("");
  const [enhancement, setEnhancement] = useState<RuleEnhancementSpec | null>(null);

  // Step 4: Build
  const [backend, setBackend] = useState<BuildBackend>("InstantPack");
  const [outputDir, setOutputDir] = useState("");
  const [packageName, setPackageName] = useState("");
  const [targetCache, setTargetCache] = useState("");
  const [buildExe, setBuildExe] = useState(true);
  const [buildWeb, setBuildWeb] = useState(true);
  const [releaseMode, setReleaseMode] = useState(true);
  const [runTests, setRunTests] = useState(false);
  const [logs, setLogs] = useState<string[]>([]);
  const [genResult, setGenResult] = useState<GenerateResult | null>(null);

  const logEndRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", darkMode);
  }, [darkMode]);

  useEffect(() => {
    logEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [logs]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    (async () => {
      try {
        const info = await invoke<BootstrapInfo>("get_bootstrap_info");
        setBoot(info);
        setOutputDir(info.default_output_dir);
        if (info.has_runtime_stubs || !info.toolchain.cargo_version) {
          setBackend("InstantPack");
          setRunTests(false);
        } else {
          setBackend("Auto");
        }
        unlisten = await listen<string>("build-log", (ev) => {
          setLogs((prev) => [...prev, ev.payload]);
        });
      } catch (err) {
        setStatusMessage(`Initialization error: ${String(err)}`);
      }
    })();
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  function sourceValue(): string {
    if (sourceMode === "fiori") return fioriRef.trim();
    if (sourceMode === "zip") return zipPath.trim();
    return dirPath.trim();
  }

  async function runInspection(opts?: {
    advance?: boolean;
    modeOverride?: SourceMode;
    valueOverride?: string;
    clearOverrides?: boolean;
    metaXml?: string | null;
    metaSynth?: boolean;
    metaFile?: string | null;
    annFile?: string | null;
    seedFile?: string | null;
  }) {
    const mode = opts?.modeOverride ?? sourceMode;
    const val = (opts?.valueOverride ?? sourceValue()).trim();
    if (!val) {
      setStatusMessage("Please choose a Fiori ID/URL, SAPUI5 .zip archive, or webapp folder.");
      return;
    }

    const useClear = opts?.clearOverrides ?? false;
    setBusyLabel("Inspecting source & checking artifacts...");
    try {
      const res = await invoke<InspectionView>("inspect_source_cmd", {
        req: {
          source_mode: mode,
          source_value: val,
          metadata_path: useClear ? null : (opts?.metaFile !== undefined ? opts.metaFile : metadataPath),
          metadata_xml: useClear
            ? null
            : (opts?.metaXml !== undefined ? opts.metaXml : metadataXmlOverride),
          metadata_synthesized_by_llm: useClear
            ? false
            : (opts?.metaSynth !== undefined ? opts.metaSynth : metadataSynthesized),
          annotations_path: useClear
            ? null
            : (opts?.annFile !== undefined ? opts.annFile : annotationsPath),
          seed_path: useClear ? null : (opts?.seedFile !== undefined ? opts.seedFile : seedPath),
          app_title: useClear ? null : appTitle.trim() || null,
          service_url: useClear ? null : serviceUrl.trim() || null,
          entity_set: useClear ? null : entitySet.trim() || null,
          gemini_api_key_supplied: Boolean(apiKey.trim() || boot?.has_env_gemini_key),
        },
      });
      setInspection(res);
      setEnhancement(res.enhancement);
      setAppTitle(res.app_title);
      setServiceUrl(res.service_url);
      setEntitySet(res.primary_entity_set ?? "");
      setPackageName(res.app_id.replace(/[^a-zA-Z0-9]+/g, "-").toLowerCase());
      setStatusMessage(`Inspected '${res.app_title}' (OData ${res.odata_version}, ${res.field_count} typed fields)`);
      if (opts?.advance) setStep(1);
    } catch (err) {
      setStatusMessage(`Inspection failed: ${String(err)}`);
    } finally {
      setBusyLabel(null);
    }
  }

  async function handleExportSampleZip() {
    try {
      const savePath = await save({
        defaultPath: "custom_qm_worklist.zip",
        filters: [{ name: "SAPUI5 ZIP Archive", extensions: ["zip"] }],
      });
      if (!savePath) return;
      const written = await invoke<string>("export_sample_zip_cmd", { outZip: savePath });
      setSourceMode("zip");
      setZipPath(written);
      setStatusMessage(`Exported sample SAPUI5 bundle to ${written}`);
    } catch (err) {
      setStatusMessage(`Export failed: ${String(err)}`);
    }
  }

  async function handleSynthesizeMetadata() {
    setBusyLabel("Synthesizing OData $metadata XML with Google Gemini...");
    try {
      const xml = await invoke<string>("synthesize_metadata_cmd", {
        req: {
          api_key: apiKey.trim(),
          model: geminiModel.trim() || "gemini-2.5-flash",
          app_ref: sourceValue() || appTitle,
          notes: metadataNotes.trim(),
        },
      });
      setMetadataXmlOverride(xml);
      setMetadataSynthesized(true);
      await runInspection({ metaXml: xml, metaSynth: true });
      setStatusMessage("Google Gemini synthesized & validated OData $metadata XML!");
    } catch (err) {
      setStatusMessage(`Gemini synthesis failed: ${String(err)}`);
    } finally {
      setBusyLabel(null);
    }
  }

  async function handleEnhanceRules() {
    if (!inspection || !enhancement) return;
    setBusyLabel("Enhancing rules & seed rows with Google Gemini...");
    try {
      const nextEnh = await invoke<RuleEnhancementSpec>("enhance_rules_cmd", {
        req: {
          source_mode: sourceMode,
          source_value: sourceValue(),
          metadata_path: metadataPath,
          metadata_xml: metadataXmlOverride,
          metadata_synthesized_by_llm: metadataSynthesized,
          annotations_path: annotationsPath,
          seed_path: seedPath,
          app_title: appTitle.trim() || null,
          service_url: serviceUrl.trim() || null,
          entity_set: entitySet.trim() || null,
          api_key: apiKey.trim(),
          model: geminiModel.trim() || "gemini-2.5-flash",
          instructions: rulesPrompt.trim(),
          base_enhancement: enhancement,
        },
      });
      setEnhancement(nextEnh);
      setStatusMessage("Updated typed button rules, data-action rules & seed records via Gemini!");
    } catch (err) {
      setStatusMessage(`Gemini enhancement failed: ${String(err)}`);
    } finally {
      setBusyLabel(null);
    }
  }

  async function handleGenerateAndBuild() {
    if (!inspection || !enhancement) return;
    setLogs([]);
    setGenResult(null);
    setBusyLabel(
      backend === "InstantPack"
        ? "Generating Rust crate & instant-packing standalone .exe + web bundle..."
        : "Generating Rust crate & building artifacts..."
    );
    try {
      const res = await invoke<GenerateResult>("generate_and_build_cmd", {
        req: {
          source_mode: sourceMode,
          source_value: sourceValue(),
          metadata_path: metadataPath,
          metadata_xml: metadataXmlOverride,
          metadata_synthesized_by_llm: metadataSynthesized,
          annotations_path: annotationsPath,
          seed_path: seedPath,
          app_title: appTitle.trim() || null,
          service_url: serviceUrl.trim() || null,
          entity_set: entitySet.trim() || null,
          enhancement,
          output_dir: outputDir.trim(),
          package_name: packageName.trim() || null,
          target_cache_dir: targetCache.trim() || null,
          backend,
          build_windows_exe: buildExe,
          build_web: buildWeb,
          release_mode: releaseMode,
          run_tests: backend === "CargoCompile" && runTests,
        },
      });
      setGenResult(res);
      setStatusMessage(`Success! Built '${res.package_name}' in ${res.output_dir}`);
    } catch (err) {
      setLogs((prev) => [...prev, `ERROR: ${String(err)}`]);
      setStatusMessage(`Build failed: ${String(err)}`);
    } finally {
      setBusyLabel(null);
    }
  }

  async function handleInstallRustup() {
    setLogs([]);
    setBusyLabel("Downloading & running official rustup-init.exe...");
    try {
      await invoke("install_rustup_cmd");
      const info = await invoke<BootstrapInfo>("get_bootstrap_info");
      setBoot(info);
      setStatusMessage("Rustup toolchain installed successfully!");
    } catch (err) {
      setLogs((prev) => [...prev, `ERROR: ${String(err)}`]);
      setStatusMessage(`Rustup install failed: ${String(err)}`);
    } finally {
      setBusyLabel(null);
    }
  }

  function slotBadge(slot: ArtifactSlot) {
    if (slot.status === "Present") return <Badge variant="success">PRESENT</Badge>;
    if (slot.status === "UserProvided") return <Badge variant="info">SUPPLIED</Badge>;
    if (slot.status === "SynthesizedByLlm") return <Badge variant="default">GEMINI</Badge>;
    if (slot.requirement === "Required") return <Badge variant="destructive">MISSING REQUIRED</Badge>;
    return <Badge variant="warning">OPTIONAL</Badge>;
  }

  const stubsReady = boot?.has_runtime_stubs ?? false;
  const hasCargo = Boolean(boot?.toolchain.cargo_version);

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-background text-foreground">
      {/* Header */}
      <header className="flex shrink-0 items-center justify-between border-b border-border bg-card px-5 py-3 shadow-2xs">
        <div className="flex items-center gap-3">
          <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-primary text-sm font-bold text-primary-foreground">
            F
          </div>
          <div>
            <h1 className="text-sm font-semibold leading-tight tracking-tight">
              Rust Fiori Generator
            </h1>
            <p className="text-xs text-muted-foreground">
              SAPUI5 / Fiori Library → Standalone Tauri + shadcn/ui Windows .exe & Web Bundle
            </p>
          </div>
        </div>

        <div className="flex items-center gap-2">
          {busyLabel && (
            <div className="flex items-center gap-1.5 rounded-md bg-accent px-2.5 py-1 text-xs font-medium text-accent-foreground">
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
              <span>{busyLabel}</span>
            </div>
          )}
          <Button size="icon" variant="ghost" onClick={() => setDarkMode((d) => !d)}>
            {darkMode ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
          </Button>
        </div>
      </header>

      {/* Body: Left Stepper + Main Step Pane */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <aside className="flex w-64 shrink-0 flex-col border-r border-border bg-card p-4">
          <div className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground">
            Generator Steps
          </div>
          <nav className="space-y-1.5">
            {STEPS.map((s) => {
              const active = step === s.id;
              return (
                <button
                  key={s.id}
                  onClick={() => setStep(s.id)}
                  className={cn(
                    "flex w-full items-start gap-2.5 rounded-lg border px-3 py-2.5 text-left transition-colors cursor-pointer",
                    active
                      ? "border-primary/40 bg-accent text-accent-foreground"
                      : "border-transparent hover:bg-muted/60"
                  )}
                >
                  <span
                    className={cn(
                      "mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full text-[11px] font-bold",
                      active
                        ? "bg-primary text-primary-foreground"
                        : "bg-secondary text-secondary-foreground"
                    )}
                  >
                    {s.id + 1}
                  </span>
                  <div className="min-w-0">
                    <div className="text-xs font-semibold leading-tight">{s.title}</div>
                    <div className="text-[11px] text-muted-foreground">{s.desc}</div>
                  </div>
                </button>
              );
            })}
          </nav>

          {inspection && (
            <>
              <Separator className="my-4" />
              <div className="space-y-2 rounded-lg border border-border bg-muted/30 p-3 text-xs">
                <div className="font-semibold truncate">{inspection.app_title}</div>
                <div className="text-[11px] text-muted-foreground">
                  OData {inspection.odata_version} · {inspection.primary_entity_set ?? "—"}
                </div>
                <div className="flex flex-wrap gap-1.5 text-[10px]">
                  <Badge variant="secondary">{inspection.field_count} fields</Badge>
                  <Badge variant="secondary">{inspection.column_count} cols</Badge>
                  <Badge variant="secondary">{inspection.action_count} actions</Badge>
                </div>
                <div className="pt-1">
                  {inspection.has_all_required ? (
                    <span className="inline-flex items-center gap-1 text-[11px] font-medium text-emerald-600 dark:text-emerald-400">
                      <CheckCircle2 className="h-3.5 w-3.5" />
                      Ready to generate
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1 text-[11px] font-medium text-amber-600 dark:text-amber-400">
                      <AlertTriangle className="h-3.5 w-3.5" />
                      Missing $metadata XML
                    </span>
                  )}
                </div>
              </div>
            </>
          )}
        </aside>

        {/* Main Content */}
        <main className="flex-1 overflow-y-auto p-6">
          <div className="mx-auto max-w-4xl space-y-5">
            {/* STEP 1 */}
            {step === 0 && (
              <>
                <div>
                  <h2 className="text-lg font-semibold tracking-tight">
                    Step 1 — Select Fiori Library Reference or Custom SAPUI5 Bundle
                  </h2>
                  <p className="text-xs text-muted-foreground">
                    Choose an official SAP Fiori App ID/URL or import your own custom SAPUI5 .zip / webapp folder.
                  </p>
                </div>

                <Tabs value={sourceMode} onValueChange={(v) => setSourceMode(v as SourceMode)}>
                  <TabsList className="grid w-full max-w-lg grid-cols-3">
                    <TabsTrigger value="fiori">SAP Fiori Library</TabsTrigger>
                    <TabsTrigger value="zip">Custom SAPUI5 .zip</TabsTrigger>
                    <TabsTrigger value="dir">webapp/ Folder</TabsTrigger>
                  </TabsList>

                  <TabsContent value="fiori" className="mt-4 space-y-4">
                    <div className="space-y-1.5">
                      <Label>Fiori App ID or Fiori Apps Library URL</Label>
                      <div className="flex gap-2">
                        <Input
                          value={fioriRef}
                          onChange={(e) => setFioriRef(e.target.value)}
                          placeholder="e.g. F0842A, F2358, or https://fioriappslibrary.hana.ondemand.com/.../#/detail/Apps('F2358')"
                        />
                        <Button
                          onClick={() => {
                            setMetadataPath(null);
                            setMetadataXmlOverride(null);
                            setMetadataSynthesized(false);
                            void runInspection({ advance: true, clearOverrides: true });
                          }}
                          disabled={Boolean(busyLabel)}
                        >
                          <Search className="h-4 w-4" />
                          Inspect
                        </Button>
                      </div>
                    </div>

                    <div className="space-y-2">
                      <Label className="text-muted-foreground">Built-in Fiori Library Catalog</Label>
                      <div className="grid gap-3 sm:grid-cols-2">
                        {(boot?.templates ?? []).map((tpl) => (
                          <Card
                            key={tpl.id}
                            className={cn(
                              "cursor-pointer transition-colors hover:border-primary/60",
                              fioriRef.toUpperCase() === tpl.id && "border-primary bg-accent/20"
                            )}
                            onClick={() => {
                              setFioriRef(tpl.id);
                              setMetadataPath(null);
                              setMetadataXmlOverride(null);
                              setMetadataSynthesized(false);
                              void runInspection({
                                advance: true,
                                modeOverride: "fiori",
                                valueOverride: tpl.id,
                                clearOverrides: true,
                              });
                            }}
                          >
                            <CardHeader className="pb-1.5">
                              <div className="flex items-center justify-between gap-2">
                                <CardTitle className="text-sm">
                                  {tpl.id} — {tpl.title}
                                </CardTitle>
                                <Badge variant={tpl.has_embedded_metadata ? "success" : "warning"}>
                                  {tpl.has_embedded_metadata ? "Built-in CSDL" : "Needs $metadata"}
                                </Badge>
                              </div>
                            </CardHeader>
                            <CardContent className="space-y-1.5 text-xs text-muted-foreground">
                              <p>{tpl.subtitle}</p>
                              <div className="flex items-center gap-2 text-[11px]">
                                <Badge variant="secondary">OData {tpl.odata_version}</Badge>
                                <span>{tpl.floorplan}</span>
                              </div>
                            </CardContent>
                          </Card>
                        ))}
                      </div>
                    </div>
                  </TabsContent>

                  <TabsContent value="zip" className="mt-4 space-y-4">
                    <Card>
                      <CardContent className="space-y-3 pt-4">
                        <Label>Custom SAPUI5 Project Archive (.zip)</Label>
                        <div className="flex gap-2">
                          <Input
                            value={zipPath}
                            onChange={(e) => setZipPath(e.target.value)}
                            placeholder="C:\path\to\custom_ui5_app.zip"
                          />
                          <Button
                            variant="outline"
                            onClick={async () => {
                              const picked = await open({
                                multiple: false,
                                filters: [{ name: "SAPUI5 ZIP", extensions: ["zip"] }],
                              });
                              if (typeof picked === "string") setZipPath(picked);
                            }}
                          >
                            <Upload className="h-4 w-4" />
                            Browse .zip
                          </Button>
                        </div>
                        <p className="text-xs text-muted-foreground">
                          Extracts manifest.json, localService/metadata.xml, XML views, JS controllers, and i18n.properties automatically.
                        </p>
                      </CardContent>
                    </Card>
                  </TabsContent>

                  <TabsContent value="dir" className="mt-4 space-y-4">
                    <Card>
                      <CardContent className="space-y-3 pt-4">
                        <Label>Local SAPUI5 Project or webapp/ Folder</Label>
                        <div className="flex gap-2">
                          <Input
                            value={dirPath}
                            onChange={(e) => setDirPath(e.target.value)}
                            placeholder="C:\path\to\my-fiori-app\webapp"
                          />
                          <Button
                            variant="outline"
                            onClick={async () => {
                              const picked = await open({ directory: true, multiple: false });
                              if (typeof picked === "string") setDirPath(picked);
                            }}
                          >
                            <FolderOpen className="h-4 w-4" />
                            Browse Folder
                          </Button>
                        </div>
                      </CardContent>
                    </Card>
                  </TabsContent>
                </Tabs>

                <div className="flex flex-wrap items-center gap-3 pt-2">
                  <Button
                    onClick={() => {
                      setMetadataPath(null);
                      setMetadataXmlOverride(null);
                      setMetadataSynthesized(false);
                      void runInspection({ advance: true, clearOverrides: true });
                    }}
                    disabled={Boolean(busyLabel)}
                  >
                    <Search className="h-4 w-4" />
                    Inspect Source & Check Artifacts
                  </Button>
                  <Button variant="outline" onClick={() => void handleExportSampleZip()}>
                    <Archive className="h-4 w-4" />
                    Export Sample Custom SAPUI5 .zip
                  </Button>
                </div>
              </>
            )}

            {/* STEP 2 */}
            {step === 1 && (
              <>
                <div>
                  <h2 className="text-lg font-semibold tracking-tight">
                    Step 2 — Required & Optional Artifacts Checklist
                  </h2>
                  <p className="text-xs text-muted-foreground">
                    Review discovered SAPUI5/OData artifacts and attach or synthesize anything missing.
                  </p>
                </div>

                {!inspection ? (
                  <Card>
                    <CardContent className="flex items-center justify-between pt-4">
                      <span className="text-xs text-muted-foreground">No active inspection yet.</span>
                      <Button size="sm" onClick={() => void runInspection()}>
                        Run Inspection
                      </Button>
                    </CardContent>
                  </Card>
                ) : (
                  <>
                    <div className="space-y-2">
                      {inspection.slots.map((slot) => (
                        <div
                          key={slot.key}
                          className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-card px-4 py-2.5"
                        >
                          <div className="min-w-0 space-y-0.5">
                            <div className="flex items-center gap-2">
                              {slotBadge(slot)}
                              <span className="text-xs font-semibold">{slot.label}</span>
                            </div>
                            <p className="text-xs text-muted-foreground">{slot.detail}</p>
                            {slot.status === "Missing" && (
                              <p className="text-[11px] text-muted-foreground/80">
                                {slot.prompt_hint}
                              </p>
                            )}
                          </div>
                        </div>
                      ))}
                    </div>

                    <Card>
                      <CardHeader>
                        <CardTitle>Supply / Override Artifacts</CardTitle>
                      </CardHeader>
                      <CardContent className="space-y-4">
                        <div className="grid gap-3 sm:grid-cols-3">
                          <div className="space-y-1">
                            <Label>App Title</Label>
                            <Input value={appTitle} onChange={(e) => setAppTitle(e.target.value)} />
                          </div>
                          <div className="space-y-1">
                            <Label>Primary EntitySet</Label>
                            <Input value={entitySet} onChange={(e) => setEntitySet(e.target.value)} />
                          </div>
                          <div className="space-y-1 sm:col-span-3">
                            <Label>SAP OData Service Base URL</Label>
                            <Input
                              value={serviceUrl}
                              onChange={(e) => setServiceUrl(e.target.value)}
                            />
                          </div>
                        </div>

                        <div className="flex flex-wrap gap-2">
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={async () => {
                              const picked = await open({
                                multiple: false,
                                filters: [{ name: "OData EDMX XML", extensions: ["xml", "edmx"] }],
                              });
                              if (typeof picked === "string") {
                                setMetadataPath(picked);
                                setMetadataXmlOverride(null);
                                setMetadataSynthesized(false);
                                void runInspection({ metaFile: picked, metaXml: null, metaSynth: false });
                              }
                            }}
                          >
                            <FileCode2 className="h-3.5 w-3.5" />
                            Attach $metadata.xml
                          </Button>
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={async () => {
                              const picked = await open({
                                multiple: false,
                                filters: [{ name: "Annotations XML", extensions: ["xml"] }],
                              });
                              if (typeof picked === "string") {
                                setAnnotationsPath(picked);
                                void runInspection({ annFile: picked });
                              }
                            }}
                          >
                            <Layers className="h-3.5 w-3.5" />
                            Attach annotations.xml
                          </Button>
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={async () => {
                              const picked = await open({
                                multiple: false,
                                filters: [{ name: "Mock Seed JSON", extensions: ["json"] }],
                              });
                              if (typeof picked === "string") {
                                setSeedPath(picked);
                                void runInspection({ seedFile: picked });
                              }
                            }}
                          >
                            <Upload className="h-3.5 w-3.5" />
                            Attach Seed JSON
                          </Button>
                          <Button size="sm" variant="secondary" onClick={() => void runInspection()}>
                            <RefreshCw className="h-3.5 w-3.5" />
                            Apply & Re-inspect
                          </Button>
                        </div>
                      </CardContent>
                    </Card>

                    {!inspection.has_all_required && (
                      <Card className="border-amber-500/40 bg-amber-500/5">
                        <CardHeader>
                          <CardTitle className="flex items-center gap-2">
                            <Sparkles className="h-4 w-4 text-primary" />
                            Missing OData $metadata — Synthesize Starter Schema with Google Gemini
                          </CardTitle>
                        </CardHeader>
                        <CardContent className="space-y-3">
                          <div className="space-y-1">
                            <Label>Domain / Entity Guidance</Label>
                            <Input
                              value={metadataNotes}
                              onChange={(e) => setMetadataNotes(e.target.value)}
                              placeholder="e.g. Usage Decision worklist with InspectionLot, Plant, DefectCount, Accepted"
                            />
                          </div>
                          <div className="flex gap-2">
                            <Input
                              type="password"
                              value={apiKey}
                              onChange={(e) => setApiKey(e.target.value)}
                              placeholder="Google Gemini API Key (or set GEMINI_API_KEY env var)"
                            />
                            <Button
                              onClick={() => void handleSynthesizeMetadata()}
                              disabled={
                                Boolean(busyLabel) ||
                                (!apiKey.trim() && !boot?.has_env_gemini_key)
                              }
                            >
                              <Sparkles className="h-4 w-4" />
                              Synthesize $metadata
                            </Button>
                          </div>
                        </CardContent>
                      </Card>
                    )}
                  </>
                )}
              </>
            )}

            {/* STEP 3 */}
            {step === 2 && (
              <>
                <div>
                  <h2 className="text-lg font-semibold tracking-tight">
                    Step 3 — Google Gemini API Key & Smart Rules (Optional)
                  </h2>
                  <p className="text-xs text-muted-foreground">
                    Your key stays strictly in memory (sent in HTTP header x-goog-api-key only) and is never written into generated binaries.
                  </p>
                </div>

                <Card>
                  <CardContent className="space-y-4 pt-4">
                    <div className="grid gap-3 sm:grid-cols-3">
                      <div className="space-y-1 sm:col-span-2">
                        <Label>Google Gemini API Key</Label>
                        <Input
                          type="password"
                          value={apiKey}
                          onChange={(e) => setApiKey(e.target.value)}
                          placeholder={
                            boot?.has_env_gemini_key
                              ? "Using GEMINI_API_KEY from environment (or paste override)"
                              : "AIza... (optional)"
                          }
                        />
                      </div>
                      <div className="space-y-1">
                        <Label>Gemini Model</Label>
                        <Input
                          value={geminiModel}
                          onChange={(e) => setGeminiModel(e.target.value)}
                        />
                      </div>
                    </div>

                    <div className="space-y-1">
                      <Label>Custom Business Rules / Controller Behavior Prompt</Label>
                      <Textarea
                        rows={4}
                        value={rulesPrompt}
                        onChange={(e) => setRulesPrompt(e.target.value)}
                        placeholder="Example: Hide Approve button when ApprovalStatus == BLOCKED. When PurchaseOrderNetAmount > 50000 set ApprovalStatus = REVIEW_REQUIRED. Generate realistic German & US supplier seed rows."
                      />
                    </div>

                    <div className="flex flex-wrap gap-2">
                      <Button
                        onClick={() => void handleEnhanceRules()}
                        disabled={
                          Boolean(busyLabel) ||
                          !inspection ||
                          (!apiKey.trim() && !boot?.has_env_gemini_key)
                        }
                      >
                        <Sparkles className="h-4 w-4" />
                        Enhance Rules & Seed Data with Gemini
                      </Button>
                      <Button
                        variant="outline"
                        onClick={() => void runInspection()}
                        disabled={Boolean(busyLabel)}
                      >
                        <RefreshCw className="h-4 w-4" />
                        Recompute Offline Defaults
                      </Button>
                    </div>
                  </CardContent>
                </Card>

                {enhancement && (
                  <Card>
                    <CardHeader>
                      <CardTitle className="flex items-center justify-between">
                        <span>Active Rules & Seed Preview</span>
                        <div className="flex gap-1.5">
                          <Badge variant="secondary">
                            {enhancement.button_rules.length} button rules
                          </Badge>
                          <Badge variant="secondary">
                            {enhancement.data_action_rules.length} data rules
                          </Badge>
                          <Badge variant="info">{enhancement.seed_rows.length} seed rows</Badge>
                        </div>
                      </CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-2 text-xs">
                      {enhancement.button_rules.map((br, i) => (
                        <div key={i} className="rounded-md bg-muted/40 px-3 py-1.5 font-mono">
                          Button <strong>{br.action_name}</strong>: hide={JSON.stringify(br.hide_when)}
                        </div>
                      ))}
                      {enhancement.data_action_rules.map((dr, i) => (
                        <div key={i} className="rounded-md bg-muted/40 px-3 py-1.5">
                          <strong>{dr.name}</strong> — WHEN{" "}
                          <span className="font-mono">
                            {dr.condition.field} {dr.condition.op} '{dr.condition.value}'
                          </span>{" "}
                          → SET{" "}
                          <span className="font-mono">
                            {dr.target_field} = '{dr.set_value}'
                          </span>
                        </div>
                      ))}
                      {enhancement.notes.map((n, i) => (
                        <p key={i} className="text-muted-foreground">
                          • {n}
                        </p>
                      ))}
                    </CardContent>
                  </Card>
                )}
              </>
            )}

            {/* STEP 4 */}
            {step === 3 && (
              <>
                <div>
                  <h2 className="text-lg font-semibold tracking-tight">
                    Step 4 — Generate Standalone Windows .exe & Web Bundle
                  </h2>
                  <p className="text-xs text-muted-foreground">
                    Instant Standalone Pack produces a single Tauri + shadcn/ui Windows .exe and static web bundle in under 1 second with zero local Cargo/Node required.
                  </p>
                </div>

                {/* Environment Card */}
                <Card>
                  <CardHeader>
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <CardTitle className="flex items-center gap-2">
                        <Zap className="h-4 w-4 text-primary" />
                        Build Engine Status
                      </CardTitle>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={async () => {
                          const info = await invoke<BootstrapInfo>("get_bootstrap_info");
                          setBoot(info);
                        }}
                      >
                        <RefreshCw className="h-3.5 w-3.5" />
                        Re-check
                      </Button>
                    </div>
                  </CardHeader>
                  <CardContent className="space-y-3 text-xs">
                    <div className="flex flex-wrap items-center gap-2">
                      {stubsReady ? (
                        <Badge variant="success">
                          Embedded Tauri + shadcn/ui Runtime Ready (No Cargo Needed)
                        </Badge>
                      ) : (
                        <Badge variant="warning">No Embedded Runtime Stubs</Badge>
                      )}
                      <Badge variant={hasCargo ? "info" : "secondary"}>
                        Cargo: {boot?.toolchain.cargo_version ?? "Not installed"}
                      </Badge>
                    </div>

                    {boot?.is_windows && !hasCargo && (
                      <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-muted/30 px-3 py-2">
                        <span className="text-muted-foreground">
                          Instant Pack works right now without Cargo. Optionally install Rustup if you want to compile custom Rust edits locally:
                        </span>
                        <Button
                          size="sm"
                          variant="outline"
                          disabled={Boolean(busyLabel)}
                          onClick={() => void handleInstallRustup()}
                        >
                          <Download className="h-3.5 w-3.5" />
                          Install Rust (rustup-init.exe)
                        </Button>
                      </div>
                    )}
                  </CardContent>
                </Card>

                {/* Build Settings */}
                <Card>
                  <CardContent className="space-y-4 pt-4">
                    <div className="space-y-2">
                      <Label>Build Mode</Label>
                      <div className="grid gap-2 sm:grid-cols-3">
                        {(
                          [
                            {
                              id: "InstantPack" as BuildBackend,
                              title: "⚡ Instant Standalone Pack",
                              sub: "No Cargo/C++ tools needed (<1s)",
                              disabled: !stubsReady,
                            },
                            {
                              id: "Auto" as BuildBackend,
                              title: "Auto",
                              sub: "Cargo if installed, else Instant Pack",
                              disabled: false,
                            },
                            {
                              id: "CargoCompile" as BuildBackend,
                              title: "🦀 Compile Rust Source",
                              sub: "Requires Cargo + linker",
                              disabled: false,
                            },
                          ] as const
                        ).map((opt) => (
                          <button
                            key={opt.id}
                            disabled={opt.disabled}
                            onClick={() => {
                              setBackend(opt.id);
                              if (opt.id === "InstantPack") setRunTests(false);
                            }}
                            className={cn(
                              "rounded-lg border p-3 text-left transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed",
                              backend === opt.id
                                ? "border-primary bg-accent/40"
                                : "border-border hover:bg-muted/40"
                            )}
                          >
                            <div className="text-xs font-semibold">{opt.title}</div>
                            <div className="text-[11px] text-muted-foreground">{opt.sub}</div>
                          </button>
                        ))}
                      </div>
                    </div>

                    <div className="grid gap-3 sm:grid-cols-2">
                      <div className="space-y-1 sm:col-span-2">
                        <Label>Output Project Directory</Label>
                        <div className="flex gap-2">
                          <Input
                            value={outputDir}
                            onChange={(e) => setOutputDir(e.target.value)}
                          />
                          <Button
                            variant="outline"
                            onClick={async () => {
                              const picked = await open({ directory: true, multiple: false });
                              if (typeof picked === "string") setOutputDir(picked);
                            }}
                          >
                            <FolderOpen className="h-4 w-4" />
                            Browse
                          </Button>
                        </div>
                      </div>

                      <div className="space-y-1">
                        <Label>Package / Executable Name</Label>
                        <Input
                          value={packageName}
                          onChange={(e) => setPackageName(e.target.value)}
                        />
                      </div>

                      {backend !== "InstantPack" && (
                        <div className="space-y-1">
                          <Label>Optional CARGO_TARGET_DIR Cache</Label>
                          <Input
                            value={targetCache}
                            onChange={(e) => setTargetCache(e.target.value)}
                            placeholder="Leave empty for <output>/target"
                          />
                        </div>
                      )}
                    </div>

                    <div className="flex flex-wrap items-center gap-5 pt-1 text-xs">
                      <label className="flex cursor-pointer items-center gap-2">
                        <Checkbox
                          checked={buildExe}
                          onCheckedChange={(c) => setBuildExe(Boolean(c))}
                        />
                        <span>Single Standalone Windows .exe</span>
                      </label>
                      <label className="flex cursor-pointer items-center gap-2">
                        <Checkbox
                          checked={buildWeb}
                          onCheckedChange={(c) => setBuildWeb(Boolean(c))}
                        />
                        <span>Standalone Web Bundle (HTML/JS/CSS)</span>
                      </label>
                      {backend !== "InstantPack" && (
                        <>
                          <label className="flex cursor-pointer items-center gap-2">
                            <Checkbox
                              checked={releaseMode}
                              onCheckedChange={(c) => setReleaseMode(Boolean(c))}
                            />
                            <span>Release Mode</span>
                          </label>
                          <label className="flex cursor-pointer items-center gap-2">
                            <Checkbox
                              checked={runTests}
                              disabled={!hasCargo}
                              onCheckedChange={(c) => setRunTests(Boolean(c))}
                            />
                            <span>Run cargo test</span>
                          </label>
                        </>
                      )}
                    </div>

                    <div className="pt-2">
                      <Button
                        size="lg"
                        disabled={Boolean(busyLabel) || !inspection?.has_all_required}
                        onClick={() => void handleGenerateAndBuild()}
                      >
                        <Rocket className="h-4 w-4" />
                        Generate Rust Project & Build .exe / Web
                      </Button>
                    </div>
                  </CardContent>
                </Card>

                {/* Result Artifacts */}
                {genResult?.outcome && (
                  <Card className="border-emerald-500/40 bg-emerald-500/5">
                    <CardHeader>
                      <CardTitle className="flex items-center gap-2 text-emerald-700 dark:text-emerald-300">
                        <CheckCircle2 className="h-4 w-4" />
                        Build Artifacts Ready ({genResult.files_count} source files generated)
                      </CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-2.5 text-xs">
                      {genResult.outcome.windows_exe_path && (
                        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-card px-3 py-2">
                          <div className="min-w-0">
                            <div className="font-semibold">Windows Standalone .exe</div>
                            <div className="truncate font-mono text-[11px] text-muted-foreground">
                              {genResult.outcome.windows_exe_path}
                            </div>
                          </div>
                          <div className="flex gap-2">
                            {boot?.is_windows && (
                              <Button
                                size="sm"
                                onClick={() =>
                                  void invoke("launch_exe_cmd", {
                                    path: genResult.outcome!.windows_exe_path,
                                  })
                                }
                              >
                                <Play className="h-3.5 w-3.5" />
                                Launch .exe
                              </Button>
                            )}
                            <Button
                              size="sm"
                              variant="outline"
                              onClick={() =>
                                void invoke("open_folder_cmd", {
                                  path: genResult.outcome!.windows_exe_path,
                                })
                              }
                            >
                              <FolderOpen className="h-3.5 w-3.5" />
                              Open Folder
                            </Button>
                          </div>
                        </div>
                      )}

                      {genResult.outcome.wasm_dist_dir && (
                        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-card px-3 py-2">
                          <div className="min-w-0">
                            <div className="font-semibold">Standalone Web Bundle</div>
                            <div className="truncate font-mono text-[11px] text-muted-foreground">
                              {genResult.outcome.wasm_dist_dir}
                            </div>
                          </div>
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={() =>
                              void invoke("open_folder_cmd", {
                                path: genResult.outcome!.wasm_dist_dir,
                              })
                            }
                          >
                            <FolderOpen className="h-3.5 w-3.5" />
                            Open Web Folder
                          </Button>
                        </div>
                      )}
                    </CardContent>
                  </Card>
                )}

                {/* Console Output */}
                <Card>
                  <CardHeader>
                    <CardTitle>Build Console</CardTitle>
                  </CardHeader>
                  <CardContent>
                    <div className="h-48 overflow-y-auto rounded-md bg-slate-950 p-3 font-mono text-[11px] text-slate-200">
                      {logs.length === 0 ? (
                        <span className="text-slate-500">
                          Output logs will stream here when you build...
                        </span>
                      ) : (
                        logs.map((line, i) => (
                          <div key={i} className="whitespace-pre-wrap break-all">
                            {line}
                          </div>
                        ))
                      )}
                      <div ref={logEndRef} />
                    </div>
                  </CardContent>
                </Card>
              </>
            )}
          </div>
        </main>
      </div>

      {/* Bottom Wizard Navigation */}
      <footer className="flex shrink-0 items-center justify-between border-t border-border bg-card px-5 py-2.5">
        <span className="truncate text-xs text-muted-foreground">{statusMessage}</span>
        <div className="flex shrink-0 items-center gap-2">
          {step > 0 && (
            <Button
              size="sm"
              variant="outline"
              onClick={() => setStep((s) => (s - 1) as WizardStep)}
            >
              <ArrowLeft className="h-3.5 w-3.5" />
              Back
            </Button>
          )}
          {step < 3 && (
            <Button
              size="sm"
              onClick={() => {
                if (step === 0 && !inspection) {
                  void runInspection({ advance: true });
                } else {
                  setStep((s) => (s + 1) as WizardStep);
                }
              }}
            >
              Next Step
              <ArrowRight className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>
      </footer>
    </div>
  );
}
