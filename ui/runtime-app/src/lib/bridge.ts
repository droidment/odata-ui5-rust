import { invoke } from "@tauri-apps/api/core";
import type { PackedAppSpec, RuntimeLayoutConfig } from "@/types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const FALLBACK_SPEC: PackedAppSpec = {
  app_id: "sap.fiori.runtime.sample",
  app_title: "SAP Fiori Horizon Runtime",
  odata_version: "V4",
  service_url: "https://sandbox.example.corp/sap/opu/odata4/sap/sample/0001/",
  entity_set: "SampleItems",
  fields: [
    {
      edm_name: "ItemId",
      label: "Item ID",
      kind: "String",
      is_key: true,
      max_length: 12,
      default_width: 130,
    },
    {
      edm_name: "Description",
      label: "Description",
      kind: "String",
      is_key: false,
      max_length: 80,
      default_width: 220,
    },
    {
      edm_name: "Status",
      label: "Status",
      kind: "String",
      is_key: false,
      max_length: 20,
      default_width: 130,
    },
  ],
  actions: [{ operation_name: "ApproveItem", label: "Approve", is_bound: true }],
  initial_columns: [
    ["ItemId", true, 130],
    ["Description", true, 220],
    ["Status", true, 130],
  ],
  initial_filters: [
    ["ItemId", true],
    ["Status", true],
  ],
  button_rules: [],
  data_rules: [],
  seed_rows: [
    { ItemId: "ITEM-1001", Description: "Standalone Fiori Horizon Sample", Status: "OPEN" },
  ],
};

export async function loadAppSpec(): Promise<PackedAppSpec> {
  if (isTauriRuntime()) {
    return await invoke<PackedAppSpec>("get_app_spec");
  }
  const el = document.getElementById("fiori-app-pack");
  if (el?.textContent) {
    try {
      return JSON.parse(el.textContent) as PackedAppSpec;
    } catch {
      // Fall through to default sample
    }
  }
  return FALLBACK_SPEC;
}

export async function loadPersistedLayout(appId: string): Promise<RuntimeLayoutConfig | null> {
  if (isTauriRuntime()) {
    try {
      const raw = await invoke<string | null>("load_layout", { appId });
      return raw ? (JSON.parse(raw) as RuntimeLayoutConfig) : null;
    } catch {
      return null;
    }
  }
  try {
    const raw = localStorage.getItem(`fiori_layout_${appId}`);
    return raw ? (JSON.parse(raw) as RuntimeLayoutConfig) : null;
  } catch {
    return null;
  }
}

export async function savePersistedLayout(
  appId: string,
  layout: RuntimeLayoutConfig
): Promise<void> {
  const json = JSON.stringify(layout, null, 2);
  if (isTauriRuntime()) {
    try {
      await invoke("save_layout", { appId, layoutJson: json });
    } catch {
      // Ignore storage failures silently
    }
    return;
  }
  try {
    localStorage.setItem(`fiori_layout_${appId}`, json);
  } catch {
    // Ignore quota errors
  }
}

export async function fetchLiveODataRows(params: {
  baseUrl: string;
  entitySet: string;
  user: string;
  pass: string;
  search: string;
}): Promise<Record<string, unknown>[]> {
  if (isTauriRuntime()) {
    return await invoke<Record<string, unknown>[]>("fetch_odata_rows", params);
  }
  const trimmed = params.baseUrl.trim().replace(/\/+$/, "");
  if (!trimmed.startsWith("http")) {
    throw new Error("Configure an http(s) SAP Gateway OData URL or stay in Demo Seed mode.");
  }
  let url = `${trimmed}/${params.entitySet}?$top=100&$format=json`;
  if (params.search.trim()) {
    url += `&$search=${encodeURIComponent(params.search.trim())}`;
  }
  const headers: Record<string, string> = { Accept: "application/json" };
  if (params.user.trim()) {
    headers["Authorization"] = `Basic ${btoa(`${params.user.trim()}:${params.pass}`)}`;
  }
  const res = await fetch(url, { headers });
  if (!res.ok) throw new Error(`OData returned HTTP ${res.status}`);
  const data = (await res.json()) as Record<string, unknown>;
  const arr =
    (Array.isArray(data.value) && data.value) ||
    (data.d && typeof data.d === "object" && Array.isArray((data.d as Record<string, unknown>).results)
      ? ((data.d as Record<string, unknown>).results as unknown[])
      : null) ||
    (Array.isArray(data.d) ? data.d : null);
  if (!arr) throw new Error("Unexpected OData JSON payload (expected 'value' or 'd.results')");
  return arr as Record<string, unknown>[];
}

export async function invokeLiveODataAction(params: {
  baseUrl: string;
  entitySet: string;
  keyProp: string;
  keyValue: string;
  operationName: string;
  label: string;
  isBound: boolean;
  user: string;
  pass: string;
}): Promise<string> {
  if (isTauriRuntime()) {
    return await invoke<string>("run_odata_action", params);
  }
  const trimmed = params.baseUrl.trim().replace(/\/+$/, "");
  if (!trimmed.startsWith("http")) {
    throw new Error("Configure an http(s) SAP Gateway OData URL.");
  }
  const endpoint = params.isBound
    ? `${trimmed}/${params.entitySet}(${params.keyProp}='${encodeURIComponent(params.keyValue)}')/${params.operationName}`
    : `${trimmed}/${params.operationName}`;
  const headers: Record<string, string> = {
    Accept: "application/json",
    "Content-Type": "application/json",
    "X-Requested-With": "XMLHttpRequest",
  };
  if (params.user.trim()) {
    headers["Authorization"] = `Basic ${btoa(`${params.user.trim()}:${params.pass}`)}`;
  }
  const res = await fetch(endpoint, { method: "POST", headers, body: "{}" });
  if (!res.ok) throw new Error(`Action ${params.operationName} failed with HTTP ${res.status}`);
  return `Executed ${params.label} on ${params.keyValue} (HTTP ${res.status})`;
}
