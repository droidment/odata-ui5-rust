export type FieldKind = "String" | "Bool" | "Int32" | "Int64" | "Float64";

export interface PackedFieldSpec {
  edm_name: string;
  label: string;
  kind: FieldKind;
  is_key: boolean;
  max_length: number | null;
  default_width: number;
}

export interface PackedActionSpec {
  operation_name: string;
  label: string;
  is_bound: boolean;
}

export interface PackedCondition {
  field: string;
  op: string;
  value: string;
}

export interface PackedButtonRule {
  action_name: string;
  always_hidden: boolean;
  hide_when: PackedCondition | null;
  disable_when: PackedCondition | null;
}

export interface PackedDataRule {
  name: string;
  enabled: boolean;
  condition: PackedCondition;
  target_field: string;
  set_value: string;
  auto_apply: boolean;
}

export interface PackedAppSpec {
  app_id: string;
  app_title: string;
  odata_version: string;
  service_url: string;
  entity_set: string;
  fields: PackedFieldSpec[];
  actions: PackedActionSpec[];
  initial_columns: [string, boolean, number][];
  initial_filters: [string, boolean][];
  button_rules: PackedButtonRule[];
  data_rules: PackedDataRule[];
  seed_rows: Record<string, unknown>[];
}

export type CompareOp =
  | "=="
  | "!="
  | "contains"
  | ">"
  | ">="
  | "<"
  | "<="
  | "empty"
  | "!empty";

export interface RuntimeCondition {
  field: string;
  op: CompareOp;
  value: string;
}

export interface RuntimeButtonRule {
  action_name: string;
  always_hidden: boolean;
  hide_when: RuntimeCondition | null;
  disable_when: RuntimeCondition | null;
}

export type RuntimeActionEffect =
  | { kind: "set_field"; field: string; value: string }
  | { kind: "run_action"; action_name: string }
  | { kind: "flag_message"; message: string };

export interface RuntimeDataRule {
  name: string;
  enabled: boolean;
  condition: RuntimeCondition;
  effect: RuntimeActionEffect;
  auto_apply: boolean;
}

export interface ColumnConfig {
  edm_name: string;
  visible: boolean;
  width: number;
}

export interface FilterConfig {
  edm_name: string;
  enabled: boolean;
}

export interface RuntimeLayoutConfig {
  columns: ColumnConfig[];
  filters: FilterConfig[];
  button_rules: RuntimeButtonRule[];
  data_rules: RuntimeDataRule[];
  odata_url: string;
  odata_version: string;
  dark_mode: boolean;
}

export type EntityRow = Record<string, string | number | boolean>;
