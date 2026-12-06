import type {
  CompareOp,
  EntityRow,
  PackedActionSpec,
  PackedAppSpec,
  PackedFieldSpec,
  RuntimeCondition,
  RuntimeLayoutConfig,
} from "@/types";

export const COMPARE_OPS: { value: CompareOp; label: string }[] = [
  { value: "==", label: "==" },
  { value: "!=", label: "!=" },
  { value: "contains", label: "contains" },
  { value: ">", label: ">" },
  { value: ">=", label: ">=" },
  { value: "<", label: "<" },
  { value: "<=", label: "<=" },
  { value: "empty", label: "is empty" },
  { value: "!empty", label: "not empty" },
];

export function normalizeOp(raw: string): CompareOp {
  switch (raw.trim()) {
    case "==":
    case "===":
      return "==";
    case "!=":
    case "!==":
      return "!=";
    case "contains":
      return "contains";
    case ">":
      return ">";
    case ">=":
      return ">=";
    case "<":
      return "<";
    case "<=":
      return "<=";
    case "empty":
      return "empty";
    case "!empty":
      return "!empty";
    default:
      return "==";
  }
}

export function coerceFieldValue(
  field: PackedFieldSpec,
  raw: unknown
): string | number | boolean {
  if (field.kind === "Bool") {
    if (typeof raw === "boolean") return raw;
    if (typeof raw === "string") {
      return ["true", "yes", "1"].includes(raw.trim().toLowerCase());
    }
    return Boolean(raw);
  }
  if (field.kind === "Int32" || field.kind === "Int64") {
    const n = typeof raw === "number" ? Math.trunc(raw) : parseInt(String(raw ?? "0"), 10);
    return Number.isFinite(n) ? n : 0;
  }
  if (field.kind === "Float64") {
    const n = typeof raw === "number" ? raw : parseFloat(String(raw ?? "0"));
    return Number.isFinite(n) ? n : 0;
  }
  if (raw === null || raw === undefined) return "";
  return String(raw);
}

export function normalizeRow(spec: PackedAppSpec, raw: Record<string, unknown>): EntityRow {
  const out: EntityRow = {};
  for (const field of spec.fields) {
    out[field.edm_name] = coerceFieldValue(field, raw[field.edm_name]);
  }
  return out;
}

export function createDefaultRow(spec: PackedAppSpec, seq: number): EntityRow {
  const row: EntityRow = {};
  for (const field of spec.fields) {
    if (field.kind === "Bool") {
      row[field.edm_name] = false;
    } else if (field.kind === "Int32" || field.kind === "Int64" || field.kind === "Float64") {
      row[field.edm_name] = 0;
    } else if (field.is_key) {
      row[field.edm_name] = `NEW-${String(seq).padStart(4, "0")}`;
    } else if (
      field.edm_name.toLowerCase().includes("status") ||
      field.edm_name.toLowerCase().includes("decision")
    ) {
      row[field.edm_name] = "OPEN";
    } else {
      row[field.edm_name] = "";
    }
  }
  return row;
}

export function formatFieldValue(field: PackedFieldSpec, val: unknown): string {
  if (val === null || val === undefined) return "";
  if (field.kind === "Float64" && typeof val === "number") {
    return val.toFixed(2);
  }
  return String(val);
}

export function parseTypedInput(
  field: PackedFieldSpec,
  raw: string
): { ok: true; value: string | number | boolean } | { ok: false; error: string } {
  const trimmed = raw.trim();
  switch (field.kind) {
    case "Bool": {
      const low = trimmed.toLowerCase();
      if (["true", "yes", "1"].includes(low)) return { ok: true, value: true };
      if (["false", "no", "0"].includes(low)) return { ok: true, value: false };
      return { ok: false, error: `Expected boolean (true/false) for ${field.label}` };
    }
    case "Int32":
    case "Int64": {
      if (!/^-?\d+$/.test(trimmed)) {
        return { ok: false, error: `Invalid integer for ${field.label}` };
      }
      const n = Number(trimmed);
      if (!Number.isSafeInteger(n)) {
        return { ok: false, error: `Integer out of range for ${field.label}` };
      }
      return { ok: true, value: n };
    }
    case "Float64": {
      const n = Number(trimmed);
      if (trimmed === "" || !Number.isFinite(n)) {
        return { ok: false, error: `Invalid decimal for ${field.label}` };
      }
      return { ok: true, value: n };
    }
    case "String": {
      if (field.max_length && raw.length > field.max_length) {
        return {
          ok: false,
          error: `${field.label} exceeds max length ${field.max_length}`,
        };
      }
      return { ok: true, value: raw };
    }
  }
}

export function defaultLayoutFromSpec(spec: PackedAppSpec): RuntimeLayoutConfig {
  const columns = spec.initial_columns
    .filter(([edm]) => spec.fields.some((f) => f.edm_name === edm))
    .map(([edm_name, visible, width]) => ({ edm_name, visible, width }));

  for (const field of spec.fields) {
    if (!columns.some((c) => c.edm_name === field.edm_name)) {
      columns.push({
        edm_name: field.edm_name,
        visible: false,
        width: field.default_width,
      });
    }
  }

  const filters = spec.fields.map((f) => {
    const match = spec.initial_filters.find(([name]) => name === f.edm_name);
    return { edm_name: f.edm_name, enabled: match ? match[1] : false };
  });

  const button_rules = spec.button_rules.map((br) => ({
    action_name: br.action_name,
    always_hidden: br.always_hidden,
    hide_when: br.hide_when
      ? {
          field: br.hide_when.field,
          op: normalizeOp(br.hide_when.op),
          value: br.hide_when.value,
        }
      : null,
    disable_when: br.disable_when
      ? {
          field: br.disable_when.field,
          op: normalizeOp(br.disable_when.op),
          value: br.disable_when.value,
        }
      : null,
  }));

  const data_rules = spec.data_rules.map((dr) => ({
    name: dr.name,
    enabled: dr.enabled,
    condition: {
      field: dr.condition.field,
      op: normalizeOp(dr.condition.op),
      value: dr.condition.value,
    },
    effect: {
      kind: "set_field" as const,
      field: dr.target_field,
      value: dr.set_value,
    },
    auto_apply: dr.auto_apply,
  }));

  return {
    columns,
    filters,
    button_rules,
    data_rules,
    odata_url: spec.service_url,
    odata_version: spec.odata_version,
    dark_mode: false,
  };
}

export function reconcileLayout(
  spec: PackedAppSpec,
  layout: RuntimeLayoutConfig
): RuntimeLayoutConfig {
  const validSet = new Set(spec.fields.map((f) => f.edm_name));
  const columns = layout.columns.filter((c) => validSet.has(c.edm_name));
  const filters = layout.filters.filter((f) => validSet.has(f.edm_name));

  for (const f of spec.fields) {
    if (!columns.some((c) => c.edm_name === f.edm_name)) {
      columns.push({ edm_name: f.edm_name, visible: false, width: f.default_width });
    }
    if (!filters.some((fl) => fl.edm_name === f.edm_name)) {
      filters.push({ edm_name: f.edm_name, enabled: false });
    }
  }
  return { ...layout, columns, filters };
}

export function evaluateCondition(
  spec: PackedAppSpec,
  cond: RuntimeCondition,
  row: EntityRow
): boolean {
  const field = spec.fields.find(
    (f) => f.edm_name.toLowerCase() === cond.field.toLowerCase()
  );
  if (!field) return false;
  const val = row[field.edm_name];
  const actualStr = formatFieldValue(field, val).trim();
  const targetStr = cond.value.trim();

  switch (cond.op) {
    case "empty":
      return actualStr.length === 0;
    case "!empty":
      return actualStr.length > 0;
    case "contains":
      return actualStr.toLowerCase().includes(targetStr.toLowerCase());
    case "==": {
      if (field.kind === "Bool") {
        const b = ["true", "yes", "1"].includes(targetStr.toLowerCase());
        return Boolean(val) === b;
      }
      const numA = Number(val);
      const numB = Number(targetStr);
      if (targetStr !== "" && Number.isFinite(numA) && Number.isFinite(numB)) {
        return Math.abs(numA - numB) < 1e-6;
      }
      return actualStr.toLowerCase() === targetStr.toLowerCase();
    }
    case "!=":
      return !evaluateCondition(spec, { ...cond, op: "==" }, row);
    case ">":
    case ">=":
    case "<":
    case "<=": {
      const a = Number(val);
      const b = Number(targetStr);
      if (targetStr === "" || !Number.isFinite(a) || !Number.isFinite(b)) return false;
      if (cond.op === ">") return a > b;
      if (cond.op === ">=") return a >= b;
      if (cond.op === "<") return a < b;
      return a <= b;
    }
  }
}

export function isButtonVisible(
  spec: PackedAppSpec,
  layout: RuntimeLayoutConfig,
  action: PackedActionSpec,
  selected: EntityRow | null
): boolean {
  const rule = layout.button_rules.find((r) => r.action_name === action.operation_name);
  if (!rule) return true;
  if (rule.always_hidden) return false;
  if (rule.hide_when && selected && evaluateCondition(spec, rule.hide_when, selected)) {
    return false;
  }
  return true;
}

export function isButtonEnabled(
  spec: PackedAppSpec,
  layout: RuntimeLayoutConfig,
  action: PackedActionSpec,
  selected: EntityRow | null
): boolean {
  if (action.is_bound && !selected) return false;
  const rule = layout.button_rules.find((r) => r.action_name === action.operation_name);
  if (!rule) return true;
  if (rule.disable_when && selected && evaluateCondition(spec, rule.disable_when, selected)) {
    return false;
  }
  return true;
}

export function getRowKey(spec: PackedAppSpec, row: EntityRow): string {
  const keyField = spec.fields.find((f) => f.is_key) ?? spec.fields[0];
  if (!keyField) return "";
  return formatFieldValue(keyField, row[keyField.edm_name]);
}

export interface RuleRunResult {
  rows: EntityRow[];
  matchedCount: number;
  updatedCount: number;
  messages: string[];
  triggeredActions: { key: string; action_name: string }[];
}

export function applyDataRules(
  spec: PackedAppSpec,
  layout: RuntimeLayoutConfig,
  rows: EntityRow[],
  autoOnly: boolean
): RuleRunResult {
  const nextRows = rows.map((r) => ({ ...r }));
  let matchedCount = 0;
  let updatedCount = 0;
  const messages: string[] = [];
  const triggeredActions: { key: string; action_name: string }[] = [];

  for (const rule of layout.data_rules) {
    if (!rule.enabled || (autoOnly && !rule.auto_apply)) continue;
    for (const row of nextRows) {
      if (!evaluateCondition(spec, rule.condition, row)) continue;
      matchedCount += 1;
      const effect = rule.effect;
      if (effect.kind === "set_field") {
        const target = spec.fields.find((f) => f.edm_name === effect.field);
        if (target) {
          const parsed = parseTypedInput(target, effect.value);
          if (parsed.ok) {
            row[target.edm_name] = parsed.value;
            updatedCount += 1;
          }
        }
      } else if (effect.kind === "run_action") {
        triggeredActions.push({
          key: getRowKey(spec, row),
          action_name: effect.action_name,
        });
      } else if (effect.kind === "flag_message") {
        messages.push(`${getRowKey(spec, row)}: ${effect.message}`);
      }
    }
  }

  return { rows: nextRows, matchedCount, updatedCount, messages, triggeredActions };
}
