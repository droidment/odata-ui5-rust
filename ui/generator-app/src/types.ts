export interface FioriTemplate {
  id: string;
  title: string;
  subtitle: string;
  category: string;
  floorplan: string;
  odata_version: string;
  primary_entity_set: string;
  default_service_url: string;
  has_embedded_metadata: boolean;
}

export interface ArtifactSlot {
  key: string;
  label: string;
  requirement: "Required" | "Recommended" | "Optional";
  status: "Present" | "Missing" | "SynthesizedByLlm" | "UserProvided";
  detail: string;
  prompt_hint: string;
}

export interface GeneratedCondition {
  field: string;
  op: string;
  value: string;
}

export interface GeneratedButtonRule {
  action_name: string;
  hide_when: GeneratedCondition | null;
  disable_when: GeneratedCondition | null;
}

export interface GeneratedDataRule {
  name: string;
  condition: GeneratedCondition;
  target_field: string;
  set_value: string;
  auto_apply: boolean;
}

export interface RuleEnhancementSpec {
  button_rules: GeneratedButtonRule[];
  data_action_rules: GeneratedDataRule[];
  seed_rows: Record<string, unknown>[];
  notes: string[];
}

export interface ToolchainStatus {
  cargo_version: string | null;
  has_windows_gnu_target: boolean;
  has_windows_msvc_target: boolean;
  has_wasm_target: boolean;
  has_mingw_gcc: boolean;
  has_mingw_strip: boolean;
  trunk_version: string | null;
  wasm_bindgen_version: string | null;
}

export interface BootstrapInfo {
  templates: FioriTemplate[];
  toolchain: ToolchainStatus;
  has_runtime_stubs: boolean;
  default_output_dir: string;
  has_env_gemini_key: boolean;
  is_windows: boolean;
}

export interface InspectionView {
  app_id: string;
  app_title: string;
  odata_version: string;
  service_url: string;
  primary_entity_set: string | null;
  field_count: number;
  column_count: number;
  filter_count: number;
  action_count: number;
  has_all_required: boolean;
  slots: ArtifactSlot[];
  enhancement: RuleEnhancementSpec;
}

export interface BuildOutcome {
  native_bin_path: string | null;
  windows_exe_path: string | null;
  wasm_dist_dir: string | null;
}

export interface GenerateResult {
  output_dir: string;
  package_name: string;
  entity_set: string;
  field_count: number;
  action_count: number;
  files_count: number;
  outcome: BuildOutcome | null;
}
