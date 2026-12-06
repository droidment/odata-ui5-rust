import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Columns3,
  FileJson,
  Filter,
  Moon,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Sun,
  Trash2,
  X,
} from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Separator } from "@/components/ui/separator";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import {
  fetchLiveODataRows,
  invokeLiveODataAction,
  isTauriRuntime,
  loadAppSpec,
  loadPersistedLayout,
  savePersistedLayout,
} from "@/lib/bridge";
import {
  COMPARE_OPS,
  applyDataRules,
  createDefaultRow,
  defaultLayoutFromSpec,
  formatFieldValue,
  getRowKey,
  isButtonEnabled,
  isButtonVisible,
  normalizeRow,
  parseTypedInput,
  reconcileLayout,
} from "@/lib/engine";
import { cn } from "@/lib/utils";
import type {
  CompareOp,
  EntityRow,
  PackedActionSpec,
  PackedAppSpec,
  PackedFieldSpec,
  RuntimeButtonRule,
  RuntimeCondition,
  RuntimeLayoutConfig,
} from "@/types";

function statusBadgeVariant(val: string) {
  const u = val.toUpperCase();
  if (["APPROVED", "ACCEPTED", "RELEASED", "COMPLETED"].some((k) => u.includes(k))) {
    return "success" as const;
  }
  if (["BLOCKED", "REJECTED", "ERROR", "CANCEL"].some((k) => u.includes(k))) {
    return "destructive" as const;
  }
  if (["REVIEW", "PENDING", "IN_PROCESS", "WARN"].some((k) => u.includes(k))) {
    return "warning" as const;
  }
  return "info" as const;
}

function isStatusLikeField(field: PackedFieldSpec): boolean {
  const l = field.edm_name.toLowerCase();
  return field.kind === "String" && (l.includes("status") || l.includes("decision") || l.includes("state"));
}

export default function App() {
  const [spec, setSpec] = useState<PackedAppSpec | null>(null);
  const [layout, setLayout] = useState<RuntimeLayoutConfig | null>(null);
  const [rows, setRows] = useState<EntityRow[]>([]);
  const [selectedIdx, setSelectedIdx] = useState<number | null>(null);
  const [editBuffers, setEditBuffers] = useState<Record<string, string>>({});
  const [editError, setEditError] = useState<string | null>(null);

  const [sourceMode, setSourceMode] = useState<"demo" | "live">("demo");
  const [odataUser, setOdataUser] = useState("");
  const [odataPass, setOdataPass] = useState("");
  const [searchQuery, setSearchQuery] = useState("");
  const [filterValues, setFilterValues] = useState<Record<string, string>>({});
  const [statusBanner, setStatusBanner] = useState("Initializing SAP Fiori runtime...");
  const [loading, setLoading] = useState(false);

  const [columnsOpen, setColumnsOpen] = useState(false);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [rulesOpen, setRulesOpen] = useState(false);
  const [jsonOpen, setJsonOpen] = useState(false);
  const [jsonDraft, setJsonDraft] = useState("");

  // New data-action rule form draft
  const [draftName, setDraftName] = useState("Flag High-Priority Record");
  const [draftCondField, setDraftCondField] = useState("");
  const [draftCondOp, setDraftCondOp] = useState<CompareOp>("!=");
  const [draftCondValue, setDraftCondValue] = useState("");
  const [draftEffectKind, setDraftEffectKind] = useState<"set_field" | "flag_message">("set_field");
  const [draftTargetField, setDraftTargetField] = useState("");
  const [draftTargetValue, setDraftTargetValue] = useState("REVIEW_REQUIRED");
  const [draftFlagMsg, setDraftFlagMsg] = useState("Rule matched row");
  const [draftAutoApply, setDraftAutoApply] = useState(false);

  // Column drag-resize refs
  const resizeState = useRef<{ edm: string; startX: number; startW: number } | null>(null);

  useEffect(() => {
    let mounted = true;
    (async () => {
      const loadedSpec = await loadAppSpec();
      if (!mounted) return;
      document.title = `${loadedSpec.app_title} — SAP Fiori`;
      const saved = await loadPersistedLayout(loadedSpec.app_id);
      const initialLayout = saved
        ? reconcileLayout(loadedSpec, saved)
        : defaultLayoutFromSpec(loadedSpec);
      const initialRows = loadedSpec.seed_rows.map((r) => normalizeRow(loadedSpec, r));
      const applied = applyDataRules(loadedSpec, initialLayout, initialRows, true);

      setSpec(loadedSpec);
      setLayout(initialLayout);
      setRows(applied.rows);
      setSelectedIdx(applied.rows.length > 0 ? 0 : null);
      if (loadedSpec.fields.length > 0) {
        setDraftCondField(loadedSpec.fields[0].edm_name);
        setDraftTargetField(loadedSpec.fields[loadedSpec.fields.length - 1].edm_name);
      }
      setStatusBanner(
        applied.updatedCount > 0
          ? `Loaded ${applied.rows.length} seeded records (auto-rules updated ${applied.updatedCount} fields)`
          : `Loaded ${applied.rows.length} strongly-typed ${loadedSpec.entity_set} records`
      );
    })();
    return () => {
      mounted = false;
    };
  }, []);

  // Sync dark mode class on <html> and persist layout changes
  useEffect(() => {
    if (!spec || !layout) return;
    document.documentElement.classList.toggle("dark", layout.dark_mode);
    const t = setTimeout(() => {
      void savePersistedLayout(spec.app_id, layout);
    }, 200);
    return () => clearTimeout(t);
  }, [spec, layout]);

  // Sync edit buffers when selected row changes
  useEffect(() => {
    if (!spec || selectedIdx === null || !rows[selectedIdx]) {
      setEditBuffers({});
      setEditError(null);
      return;
    }
    const row = rows[selectedIdx];
    const next: Record<string, string> = {};
    for (const f of spec.fields) {
      next[f.edm_name] = formatFieldValue(f, row[f.edm_name]);
    }
    setEditBuffers(next);
    setEditError(null);
  }, [spec, selectedIdx, rows]);

  // Global mouse listeners for column drag-resize
  useEffect(() => {
    const onMove = (ev: MouseEvent) => {
      const st = resizeState.current;
      if (!st) return;
      const nextWidth = Math.max(70, Math.min(520, Math.round(st.startW + (ev.clientX - st.startX))));
      setLayout((prev) =>
        prev
          ? {
              ...prev,
              columns: prev.columns.map((c) =>
                c.edm_name === st.edm ? { ...c, width: nextWidth } : c
              ),
            }
          : prev
      );
    };
    const onUp = () => {
      resizeState.current = null;
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, []);

  const fieldMap = useMemo(() => {
    const map = new Map<string, PackedFieldSpec>();
    spec?.fields.forEach((f) => map.set(f.edm_name, f));
    return map;
  }, [spec]);

  const filteredIndices = useMemo(() => {
    if (!spec || !layout) return [];
    const q = searchQuery.trim().toLowerCase();
    const activeFilters = layout.filters.filter((f) => f.enabled);
    const out: number[] = [];
    rows.forEach((row, idx) => {
      if (q) {
        const hit = spec.fields.some((f) =>
          formatFieldValue(f, row[f.edm_name]).toLowerCase().includes(q)
        );
        if (!hit) return;
      }
      for (const flt of activeFilters) {
        const needle = (filterValues[flt.edm_name] ?? "").trim().toLowerCase();
        if (!needle) continue;
        const f = fieldMap.get(flt.edm_name);
        if (f && !formatFieldValue(f, row[f.edm_name]).toLowerCase().includes(needle)) {
          return;
        }
      }
      out.push(idx);
    });
    return out;
  }, [spec, layout, rows, searchQuery, filterValues, fieldMap]);

  if (!spec || !layout) {
    return (
      <div className="flex h-screen items-center justify-center text-sm text-muted-foreground">
        Loading SAP Fiori Horizon Runtime...
      </div>
    );
  }

  const selectedRow = selectedIdx !== null ? (rows[selectedIdx] ?? null) : null;
  const visibleColumns = layout.columns
    .filter((c) => c.visible)
    .map((c) => ({ config: c, field: fieldMap.get(c.edm_name)! }))
    .filter((item) => Boolean(item.field));

  const activeFilters = layout.filters
    .filter((f) => f.enabled)
    .map((f) => fieldMap.get(f.edm_name))
    .filter((f): f is PackedFieldSpec => Boolean(f));

  async function handleRefresh(modeOverride?: "demo" | "live") {
    if (!spec || !layout) return;
    const mode = modeOverride ?? sourceMode;
    if (mode === "demo") {
      const fresh = spec.seed_rows.map((r) => normalizeRow(spec, r));
      const res = applyDataRules(spec, layout, fresh, true);
      setRows(res.rows);
      setSelectedIdx(res.rows.length > 0 ? 0 : null);
      setStatusBanner(
        `Reloaded ${res.rows.length} demo records (auto-rules updated ${res.updatedCount})`
      );
      return;
    }
    setLoading(true);
    setStatusBanner(`Fetching live OData from ${layout.odata_url}...`);
    try {
      const rawRows = await fetchLiveODataRows({
        baseUrl: layout.odata_url,
        entitySet: spec.entity_set,
        user: odataUser,
        pass: odataPass,
        search: searchQuery,
      });
      const normalized = rawRows.map((r) => normalizeRow(spec, r));
      const res = applyDataRules(spec, layout, normalized, true);
      setRows(res.rows);
      setSelectedIdx(res.rows.length > 0 ? 0 : null);
      setStatusBanner(
        `Loaded ${res.rows.length} live OData rows (auto-rules updated ${res.updatedCount})`
      );
    } catch (err) {
      setStatusBanner(`OData error: ${err instanceof Error ? err.message : String(err)}`);
    } finally {
      setLoading(false);
    }
  }

  async function handleRunAction(action: PackedActionSpec) {
    if (!spec || !layout) return;
    const keyField = spec.fields.find((f) => f.is_key) ?? spec.fields[0];
    const keyVal = selectedRow ? getRowKey(spec, selectedRow) : "";

    if (sourceMode === "live") {
      setLoading(true);
      try {
        const msg = await invokeLiveODataAction({
          baseUrl: layout.odata_url,
          entitySet: spec.entity_set,
          keyProp: keyField?.edm_name ?? "ID",
          keyValue: keyVal,
          operationName: action.operation_name,
          label: action.label,
          isBound: action.is_bound,
          user: odataUser,
          pass: odataPass,
        });
        setStatusBanner(msg);
      } catch (err) {
        setStatusBanner(`Action error: ${err instanceof Error ? err.message : String(err)}`);
      } finally {
        setLoading(false);
      }
      return;
    }

    if (selectedIdx === null || !rows[selectedIdx]) {
      setStatusBanner(`Executed '${action.label}' (no row selected)`);
      return;
    }
    const op = action.operation_name.toLowerCase();
    const updated = rows.map((row, idx) => {
      if (idx !== selectedIdx) return row;
      const clone = { ...row };
      for (const f of spec.fields) {
        const fn = f.edm_name.toLowerCase();
        if (f.kind === "Bool" && (fn.includes("release") || fn.includes("approv"))) {
          clone[f.edm_name] = !(op.includes("cancel") || op.includes("block") || op.includes("reject"));
        } else if (fn.includes("status") || fn.includes("decision")) {
          clone[f.edm_name] =
            op.includes("cancel") || op.includes("block") || op.includes("reject")
              ? "BLOCKED"
              : op.includes("accept") || op.includes("approv")
                ? "APPROVED"
                : "RELEASED";
        }
      }
      return clone;
    });
    setRows(updated);
    setStatusBanner(`Executed '${action.label}' on ${keyVal}`);
  }

  function handleExecuteRules() {
    if (!spec || !layout) return;
    const res = applyDataRules(spec, layout, rows, false);
    setRows(res.rows);
    setStatusBanner(
      res.messages.length > 0
        ? res.messages.join(" | ")
        : `Evaluated rules: ${res.matchedCount} matches, ${res.updatedCount} fields updated`
    );
  }

  function handleFieldEdit(field: PackedFieldSpec, raw: string) {
    setEditBuffers((prev) => ({ ...prev, [field.edm_name]: raw }));
    if (selectedIdx === null) return;
    const parsed = parseTypedInput(field, raw);
    if (!parsed.ok) {
      setEditError(parsed.error);
      return;
    }
    setEditError(null);
    setRows((prev) =>
      prev.map((row, idx) =>
        idx === selectedIdx ? { ...row, [field.edm_name]: parsed.value } : row
      )
    );
  }

  function ensureButtonRule(actionName: string): RuntimeButtonRule {
    return (
      layout!.button_rules.find((r) => r.action_name === actionName) ?? {
        action_name: actionName,
        always_hidden: false,
        hide_when: null,
        disable_when: null,
      }
    );
  }

  function upsertButtonRule(nextRule: RuntimeButtonRule) {
    setLayout((prev) => {
      if (!prev) return prev;
      const exists = prev.button_rules.some((r) => r.action_name === nextRule.action_name);
      const button_rules = exists
        ? prev.button_rules.map((r) => (r.action_name === nextRule.action_name ? nextRule : r))
        : [...prev.button_rules, nextRule];
      return { ...prev, button_rules };
    });
  }

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-background text-foreground">
      {/* Horizon Shell Bar */}
      <header className="shrink-0 border-b border-border bg-card px-4 py-2.5 shadow-2xs">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-3">
            <div className="flex h-7 w-7 items-center justify-center rounded-md bg-primary text-xs font-bold text-primary-foreground">
              F
            </div>
            <div>
              <h1 className="text-sm font-semibold leading-tight tracking-tight">
                {spec.app_title}
              </h1>
              <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                <span>{spec.entity_set}</span>
                <span>•</span>
                <span>
                  {filteredIndices.length} / {rows.length} rows
                </span>
                <span>•</span>
                <span>OData {layout.odata_version}</span>
                {isTauriRuntime() && (
                  <>
                    <span>•</span>
                    <span className="text-primary font-medium">Desktop Native</span>
                  </>
                )}
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            <Tabs
              value={sourceMode}
              onValueChange={(v) => {
                const next = v as "demo" | "live";
                setSourceMode(next);
                if (next === "demo") void handleRefresh("demo");
              }}
            >
              <TabsList>
                <TabsTrigger value="demo">Demo Seed</TabsTrigger>
                <TabsTrigger value="live">Live OData</TabsTrigger>
              </TabsList>
            </Tabs>

            <Button size="sm" variant="outline" onClick={() => void handleRefresh()} disabled={loading}>
              <RefreshCw className={cn("h-3.5 w-3.5", loading && "animate-spin")} />
              Refresh
            </Button>

            <Separator orientation="vertical" className="mx-1 h-5" />

            <Button size="sm" variant="outline" onClick={() => setColumnsOpen(true)}>
              <Columns3 className="h-3.5 w-3.5" />
              Columns
            </Button>
            <Button size="sm" variant="outline" onClick={() => setFiltersOpen(true)}>
              <Filter className="h-3.5 w-3.5" />
              Adapt Filters
            </Button>
            <Button size="sm" variant="outline" onClick={() => setRulesOpen(true)}>
              <SlidersHorizontal className="h-3.5 w-3.5" />
              Rules & Actions
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                setJsonDraft(JSON.stringify(layout, null, 2));
                setJsonOpen(true);
              }}
            >
              <FileJson className="h-3.5 w-3.5" />
              Variant JSON
            </Button>

            <Separator orientation="vertical" className="mx-1 h-5" />

            <Button
              size="icon"
              variant="ghost"
              title="Reset layout to generator defaults"
              onClick={() => {
                const reset = defaultLayoutFromSpec(spec);
                reset.odata_url = layout.odata_url;
                reset.dark_mode = layout.dark_mode;
                setLayout(reset);
                setStatusBanner("Reset columns, filters & rules to generator defaults");
              }}
            >
              <RotateCcw className="h-4 w-4" />
            </Button>
            <Button
              size="icon"
              variant="ghost"
              title="Toggle Light / Dark theme"
              onClick={() => setLayout((p) => (p ? { ...p, dark_mode: !p.dark_mode } : p))}
            >
              {layout.dark_mode ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
            </Button>
          </div>
        </div>

        {sourceMode === "live" && (
          <div className="mt-2.5 flex flex-wrap items-center gap-2 border-t border-border pt-2.5">
            <Label className="text-muted-foreground">OData URL</Label>
            <Input
              className="w-80 flex-1 min-w-[240px]"
              value={layout.odata_url}
              onChange={(e) =>
                setLayout((p) => (p ? { ...p, odata_url: e.target.value } : p))
              }
              placeholder="https://sap-gateway.corp/sap/opu/odata4/..."
            />
            <Input
              className="w-32"
              value={odataUser}
              onChange={(e) => setOdataUser(e.target.value)}
              placeholder="SAP User"
            />
            <Input
              className="w-32"
              type="password"
              value={odataPass}
              onChange={(e) => setOdataPass(e.target.value)}
              placeholder="Password"
            />
            <Button size="sm" onClick={() => void handleRefresh("live")} disabled={loading}>
              Connect & Fetch
            </Button>
          </div>
        )}
      </header>

      {/* Main Split Workspace: Worklist + Object Inspector */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* Worklist Column */}
        <main className="flex min-w-0 flex-1 flex-col gap-3 overflow-hidden p-4">
          {/* Dynamic FilterBar */}
          <div className="flex flex-wrap items-end gap-2.5 rounded-lg border border-border bg-card p-3 shadow-2xs">
            <div className="flex flex-col gap-1 min-w-[210px] flex-1 max-w-xs">
              <Label className="text-muted-foreground">Quick Search</Label>
              <div className="relative">
                <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-muted-foreground" />
                <Input
                  className="pl-8"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Filter across all columns..."
                />
              </div>
            </div>

            {activeFilters.map((field) => (
              <div key={field.edm_name} className="flex flex-col gap-1 w-40">
                <Label className="text-muted-foreground truncate">{field.label}</Label>
                <Input
                  value={filterValues[field.edm_name] ?? ""}
                  onChange={(e) =>
                    setFilterValues((prev) => ({ ...prev, [field.edm_name]: e.target.value }))
                  }
                  placeholder={`Filter ${field.label}...`}
                />
              </div>
            ))}

            {(searchQuery || Object.values(filterValues).some(Boolean)) && (
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  setSearchQuery("");
                  setFilterValues({});
                }}
              >
                <X className="h-3.5 w-3.5" />
                Clear
              </Button>
            )}
          </div>

          {/* Action Toolbar */}
          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              onClick={() => {
                const next = createDefaultRow(spec, rows.length + 101);
                setRows((prev) => [...prev, next]);
                setSelectedIdx(rows.length);
                setStatusBanner("Created new strongly-typed record");
              }}
            >
              <Plus className="h-3.5 w-3.5" />
              New Record
            </Button>
            <Button size="sm" variant="secondary" onClick={handleExecuteRules}>
              <Play className="h-3.5 w-3.5" />
              Run Data Rules ({layout.data_rules.filter((r) => r.enabled).length})
            </Button>

            <Separator orientation="vertical" className="mx-1 h-5" />

            {spec.actions.map((act) => {
              if (!isButtonVisible(spec, layout, act, selectedRow)) return null;
              const enabled = isButtonEnabled(spec, layout, act, selectedRow);
              return (
                <Button
                  key={act.operation_name}
                  size="sm"
                  variant="outline"
                  disabled={!enabled || loading}
                  onClick={() => void handleRunAction(act)}
                >
                  {act.label}
                </Button>
              );
            })}
          </div>

          {/* Resizable Data Table */}
          <div className="min-h-0 flex-1 overflow-auto rounded-lg border border-border bg-card shadow-2xs">
            {visibleColumns.length === 0 ? (
              <div className="flex h-full items-center justify-center p-8 text-sm text-muted-foreground">
                All columns are hidden. Click <strong className="mx-1">Columns</strong> above to show fields.
              </div>
            ) : (
              <table className="w-max min-w-full border-collapse text-sm">
                <thead className="sticky top-0 z-10 bg-muted/90 backdrop-blur-xs">
                  <tr className="border-b border-border">
                    {visibleColumns.map(({ config, field }) => (
                      <th
                        key={field.edm_name}
                        style={{ width: config.width, minWidth: config.width }}
                        className="relative select-none border-r border-border/60 px-3 py-2 text-left text-xs font-semibold text-muted-foreground last:border-r-0"
                      >
                        <div className="truncate pr-2">{field.label}</div>
                        <div
                          onMouseDown={(e) => {
                            e.preventDefault();
                            resizeState.current = {
                              edm: field.edm_name,
                              startX: e.clientX,
                              startW: config.width,
                            };
                          }}
                          title="Drag to resize column"
                          className="absolute right-0 top-0 h-full w-1.5 cursor-col-resize hover:bg-primary/50"
                        />
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {filteredIndices.map((dataIdx) => {
                    const row = rows[dataIdx];
                    const selected = selectedIdx === dataIdx;
                    return (
                      <tr
                        key={dataIdx}
                        onClick={() => setSelectedIdx(dataIdx)}
                        className={cn(
                          "cursor-pointer border-b border-border/60 transition-colors hover:bg-accent/50",
                          selected && "bg-accent text-accent-foreground"
                        )}
                      >
                        {visibleColumns.map(({ config, field }, colIdx) => {
                          const text = formatFieldValue(field, row[field.edm_name]);
                          return (
                            <td
                              key={field.edm_name}
                              style={{ width: config.width, maxWidth: config.width }}
                              className="truncate px-3 py-2 text-xs"
                            >
                              {isStatusLikeField(field) && text ? (
                                <Badge variant={statusBadgeVariant(text)}>{text}</Badge>
                              ) : field.kind === "Bool" ? (
                                <Badge variant={row[field.edm_name] ? "info" : "secondary"}>
                                  {row[field.edm_name] ? "Yes" : "No"}
                                </Badge>
                              ) : colIdx === 0 ? (
                                <span className="font-semibold">{text}</span>
                              ) : (
                                text
                              )}
                            </td>
                          );
                        })}
                      </tr>
                    );
                  })}
                  {filteredIndices.length === 0 && (
                    <tr>
                      <td
                        colSpan={visibleColumns.length}
                        className="p-8 text-center text-xs text-muted-foreground"
                      >
                        No matching records found.
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            )}
          </div>
        </main>

        {/* Object Inspector Panel */}
        <aside className="flex w-96 shrink-0 flex-col border-l border-border bg-card">
          <div className="border-b border-border px-4 py-3">
            <h2 className="text-sm font-semibold">Object Inspector</h2>
            <p className="text-xs text-muted-foreground">
              {selectedRow ? `Key: ${getRowKey(spec, selectedRow)}` : "Select a row to inspect & edit"}
            </p>
          </div>

          {selectedRow ? (
            <div className="flex min-h-0 flex-1 flex-col overflow-hidden">
              <div className="flex flex-wrap gap-1.5 border-b border-border bg-muted/30 px-4 py-2.5">
                {spec.actions.map((act) => {
                  if (!isButtonVisible(spec, layout, act, selectedRow)) return null;
                  const enabled = isButtonEnabled(spec, layout, act, selectedRow);
                  return (
                    <Button
                      key={act.operation_name}
                      size="sm"
                      variant="outline"
                      disabled={!enabled || loading}
                      onClick={() => void handleRunAction(act)}
                    >
                      {act.label}
                    </Button>
                  );
                })}
              </div>

              {editError && (
                <div className="border-b border-destructive/30 bg-destructive/10 px-4 py-2 text-xs text-destructive">
                  {editError}
                </div>
              )}

              <div className="flex-1 space-y-3 overflow-y-auto p-4">
                {spec.fields.map((field) => (
                  <div key={field.edm_name} className="space-y-1">
                    <div className="flex items-center justify-between">
                      <Label htmlFor={`fld-${field.edm_name}`}>{field.label}</Label>
                      <span className="text-[10px] font-mono text-muted-foreground">
                        {field.kind}
                        {field.is_key ? " · KEY" : ""}
                      </span>
                    </div>
                    <Input
                      id={`fld-${field.edm_name}`}
                      disabled={field.is_key}
                      value={editBuffers[field.edm_name] ?? ""}
                      onChange={(e) => handleFieldEdit(field, e.target.value)}
                    />
                  </div>
                ))}
              </div>
            </div>
          ) : (
            <div className="flex flex-1 items-center justify-center p-6 text-center text-xs text-muted-foreground">
              Click any record in the Worklist table to edit strongly-typed fields or trigger bound OData actions.
            </div>
          )}
        </aside>
      </div>

      {/* Bottom Status Bar */}
      <footer className="flex shrink-0 items-center justify-between border-t border-border bg-card px-4 py-1.5 text-xs text-muted-foreground">
        <span className="truncate">{statusBanner}</span>
        <span className="shrink-0 font-mono text-[11px]">{spec.app_id}</span>
      </footer>

      {/* Columns Customization Dialog */}
      <Dialog open={columnsOpen} onOpenChange={setColumnsOpen}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>Columns — Add, Reorder & Resize</DialogTitle>
            <DialogDescription>
              Updates apply immediately to the table and persist automatically.
            </DialogDescription>
          </DialogHeader>
          <div className="max-h-[52vh] space-y-2 overflow-y-auto pr-1">
            {layout.columns.map((col, idx) => {
              const f = fieldMap.get(col.edm_name);
              if (!f) return null;
              return (
                <div
                  key={col.edm_name}
                  className="flex items-center gap-2.5 rounded-md border border-border bg-muted/20 px-3 py-2"
                >
                  <Checkbox
                    checked={col.visible}
                    onCheckedChange={(checked) =>
                      setLayout((prev) =>
                        prev
                          ? {
                              ...prev,
                              columns: prev.columns.map((c, i) =>
                                i === idx ? { ...c, visible: Boolean(checked) } : c
                              ),
                            }
                          : prev
                      )
                    }
                  />
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-xs font-medium">{f.label}</div>
                    <div className="truncate text-[10px] font-mono text-muted-foreground">
                      {f.edm_name}
                    </div>
                  </div>
                  <div className="flex items-center gap-1">
                    <Input
                      type="number"
                      min={60}
                      max={520}
                      className="h-7 w-20 text-xs"
                      value={Math.round(col.width)}
                      onChange={(e) => {
                        const w = Math.max(60, Math.min(520, Number(e.target.value) || 120));
                        setLayout((prev) =>
                          prev
                            ? {
                                ...prev,
                                columns: prev.columns.map((c, i) =>
                                  i === idx ? { ...c, width: w } : c
                                ),
                              }
                            : prev
                        );
                      }}
                    />
                    <span className="text-[11px] text-muted-foreground">px</span>
                  </div>
                  <Button
                    size="icon"
                    variant="ghost"
                    disabled={idx === 0}
                    onClick={() =>
                      setLayout((prev) => {
                        if (!prev) return prev;
                        const next = [...prev.columns];
                        [next[idx - 1], next[idx]] = [next[idx], next[idx - 1]];
                        return { ...prev, columns: next };
                      })
                    }
                  >
                    <ArrowUp className="h-3.5 w-3.5" />
                  </Button>
                  <Button
                    size="icon"
                    variant="ghost"
                    disabled={idx === layout.columns.length - 1}
                    onClick={() =>
                      setLayout((prev) => {
                        if (!prev) return prev;
                        const next = [...prev.columns];
                        [next[idx + 1], next[idx]] = [next[idx], next[idx + 1]];
                        return { ...prev, columns: next };
                      })
                    }
                  >
                    <ArrowDown className="h-3.5 w-3.5" />
                  </Button>
                </div>
              );
            })}
          </div>
          <DialogFooter>
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                setLayout((prev) =>
                  prev
                    ? { ...prev, columns: prev.columns.map((c) => ({ ...c, visible: true })) }
                    : prev
                )
              }
            >
              Show All
            </Button>
            <Button size="sm" onClick={() => setColumnsOpen(false)}>
              Done
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Adapt Filters Dialog */}
      <Dialog open={filtersOpen} onOpenChange={setFiltersOpen}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>Adapt FilterBar Fields</DialogTitle>
            <DialogDescription>
              Toggle which strongly-typed properties appear in the top FilterBar.
            </DialogDescription>
          </DialogHeader>
          <div className="max-h-[50vh] space-y-2 overflow-y-auto pr-1">
            {layout.filters.map((flt, idx) => {
              const f = fieldMap.get(flt.edm_name);
              if (!f) return null;
              return (
                <label
                  key={flt.edm_name}
                  className="flex cursor-pointer items-center gap-2.5 rounded-md border border-border px-3 py-2 hover:bg-muted/40"
                >
                  <Checkbox
                    checked={flt.enabled}
                    onCheckedChange={(checked) =>
                      setLayout((prev) =>
                        prev
                          ? {
                              ...prev,
                              filters: prev.filters.map((item, i) =>
                                i === idx ? { ...item, enabled: Boolean(checked) } : item
                              ),
                            }
                          : prev
                      )
                    }
                  />
                  <span className="text-xs font-medium">{f.label}</span>
                  <span className="ml-auto font-mono text-[10px] text-muted-foreground">
                    {f.edm_name}
                  </span>
                </label>
              );
            })}
          </div>
          <DialogFooter>
            <Button size="sm" onClick={() => setFiltersOpen(false)}>
              Done
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Rules & Actions Dialog */}
      <Dialog open={rulesOpen} onOpenChange={setRulesOpen}>
        <DialogContent className="max-w-3xl">
          <DialogHeader>
            <DialogTitle>Dynamic Button & Data-Action Rules</DialogTitle>
            <DialogDescription>
              Hide/disable buttons by record state or trigger field updates based on live data.
            </DialogDescription>
          </DialogHeader>
          <div className="max-h-[58vh] space-y-5 overflow-y-auto pr-1">
            <section className="space-y-2.5">
              <h3 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                1. Button Visibility & Enablement
              </h3>
              {spec.actions.map((act) => {
                const rule = ensureButtonRule(act.operation_name);
                const firstField = spec.fields[0]?.edm_name ?? "";
                return (
                  <div
                    key={act.operation_name}
                    className="space-y-2 rounded-lg border border-border bg-muted/20 p-3"
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-semibold">{act.label}</span>
                      <label className="flex cursor-pointer items-center gap-1.5 text-xs">
                        <Checkbox
                          checked={rule.always_hidden}
                          onCheckedChange={(checked) =>
                            upsertButtonRule({ ...rule, always_hidden: Boolean(checked) })
                          }
                        />
                        Always Hide
                      </label>
                    </div>

                    <ConditionRowEditor
                      label="Hide when:"
                      fields={spec.fields}
                      condition={rule.hide_when}
                      defaultField={firstField}
                      onChange={(nextCond) => upsertButtonRule({ ...rule, hide_when: nextCond })}
                    />
                    <ConditionRowEditor
                      label="Disable when:"
                      fields={spec.fields}
                      condition={rule.disable_when}
                      defaultField={firstField}
                      onChange={(nextCond) => upsertButtonRule({ ...rule, disable_when: nextCond })}
                    />
                  </div>
                );
              })}
            </section>

            <Separator />

            <section className="space-y-2.5">
              <h3 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
                2. Data-Driven Action Rules (WHEN → THEN)
              </h3>
              {layout.data_rules.map((dr, idx) => (
                <div
                  key={`${dr.name}-${idx}`}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-muted/20 p-3 text-xs"
                >
                  <div className="flex items-center gap-2">
                    <Checkbox
                      checked={dr.enabled}
                      onCheckedChange={(checked) =>
                        setLayout((prev) =>
                          prev
                            ? {
                                ...prev,
                                data_rules: prev.data_rules.map((r, i) =>
                                  i === idx ? { ...r, enabled: Boolean(checked) } : r
                                ),
                              }
                            : prev
                        )
                      }
                    />
                    <div>
                      <div className="font-semibold">{dr.name}</div>
                      <div className="text-[11px] text-muted-foreground">
                        WHEN <span className="font-mono">{dr.condition.field}</span>{" "}
                        {dr.condition.op} '{dr.condition.value}' →{" "}
                        {dr.effect.kind === "set_field"
                          ? `SET ${dr.effect.field} = '${dr.effect.value}'`
                          : dr.effect.kind === "flag_message"
                            ? `FLAG '${dr.effect.message}'`
                            : `RUN ${dr.effect.action_name}`}
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <label className="flex cursor-pointer items-center gap-1 text-[11px]">
                      <Checkbox
                        checked={dr.auto_apply}
                        onCheckedChange={(checked) =>
                          setLayout((prev) =>
                            prev
                              ? {
                                  ...prev,
                                  data_rules: prev.data_rules.map((r, i) =>
                                    i === idx ? { ...r, auto_apply: Boolean(checked) } : r
                                  ),
                                }
                              : prev
                          )
                        }
                      />
                      Auto
                    </label>
                    <Button
                      size="icon"
                      variant="ghost"
                      onClick={() =>
                        setLayout((prev) =>
                          prev
                            ? { ...prev, data_rules: prev.data_rules.filter((_, i) => i !== idx) }
                            : prev
                        )
                      }
                    >
                      <Trash2 className="h-3.5 w-3.5 text-destructive" />
                    </Button>
                  </div>
                </div>
              ))}

              {/* Add New Rule Form */}
              <div className="space-y-2.5 rounded-lg border border-dashed border-border p-3">
                <div className="text-xs font-semibold">+ Add New Data Rule</div>
                <Input
                  value={draftName}
                  onChange={(e) => setDraftName(e.target.value)}
                  placeholder="Rule name"
                />
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="font-semibold text-muted-foreground">WHEN</span>
                  <select
                    className="h-8 rounded-md border border-input bg-card px-2 text-xs"
                    value={draftCondField}
                    onChange={(e) => setDraftCondField(e.target.value)}
                  >
                    {spec.fields.map((f) => (
                      <option key={f.edm_name} value={f.edm_name}>
                        {f.label}
                      </option>
                    ))}
                  </select>
                  <select
                    className="h-8 rounded-md border border-input bg-card px-2 text-xs"
                    value={draftCondOp}
                    onChange={(e) => setDraftCondOp(e.target.value as CompareOp)}
                  >
                    {COMPARE_OPS.map((o) => (
                      <option key={o.value} value={o.value}>
                        {o.label}
                      </option>
                    ))}
                  </select>
                  <Input
                    className="w-32"
                    value={draftCondValue}
                    onChange={(e) => setDraftCondValue(e.target.value)}
                    placeholder="Value"
                  />
                </div>
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="font-semibold text-muted-foreground">THEN</span>
                  <select
                    className="h-8 rounded-md border border-input bg-card px-2 text-xs"
                    value={draftEffectKind}
                    onChange={(e) =>
                      setDraftEffectKind(e.target.value as "set_field" | "flag_message")
                    }
                  >
                    <option value="set_field">Set Field</option>
                    <option value="flag_message">Flag Message</option>
                  </select>
                  {draftEffectKind === "set_field" ? (
                    <>
                      <select
                        className="h-8 rounded-md border border-input bg-card px-2 text-xs"
                        value={draftTargetField}
                        onChange={(e) => setDraftTargetField(e.target.value)}
                      >
                        {spec.fields.map((f) => (
                          <option key={f.edm_name} value={f.edm_name}>
                            {f.label}
                          </option>
                        ))}
                      </select>
                      <Input
                        className="w-36"
                        value={draftTargetValue}
                        onChange={(e) => setDraftTargetValue(e.target.value)}
                        placeholder="New value"
                      />
                    </>
                  ) : (
                    <Input
                      className="w-56"
                      value={draftFlagMsg}
                      onChange={(e) => setDraftFlagMsg(e.target.value)}
                      placeholder="Banner message"
                    />
                  )}
                  <label className="flex cursor-pointer items-center gap-1.5">
                    <Checkbox
                      checked={draftAutoApply}
                      onCheckedChange={(c) => setDraftAutoApply(Boolean(c))}
                    />
                    Auto-apply
                  </label>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      const effect =
                        draftEffectKind === "set_field"
                          ? {
                              kind: "set_field" as const,
                              field: draftTargetField,
                              value: draftTargetValue,
                            }
                          : { kind: "flag_message" as const, message: draftFlagMsg };
                      setLayout((prev) =>
                        prev
                          ? {
                              ...prev,
                              data_rules: [
                                ...prev.data_rules,
                                {
                                  name: draftName.trim() || "Custom Rule",
                                  enabled: true,
                                  condition: {
                                    field: draftCondField,
                                    op: draftCondOp,
                                    value: draftCondValue,
                                  },
                                  effect,
                                  auto_apply: draftAutoApply,
                                },
                              ],
                            }
                          : prev
                      );
                      setStatusBanner(`Added data rule '${draftName}'`);
                    }}
                  >
                    Add Rule
                  </Button>
                </div>
              </div>
            </section>
          </div>
          <DialogFooter>
            <Button size="sm" variant="secondary" onClick={handleExecuteRules}>
              <Play className="h-3.5 w-3.5" />
              Run Enabled Rules Now
            </Button>
            <Button size="sm" onClick={() => setRulesOpen(false)}>
              Done
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Variant JSON Export / Hot-Import Dialog */}
      <Dialog open={jsonOpen} onOpenChange={setJsonOpen}>
        <DialogContent className="max-w-2xl">
          <DialogHeader>
            <DialogTitle>Variant JSON (Export / Hot-Import)</DialogTitle>
            <DialogDescription>
              Edit or share columns, widths, filters, and button/data rules live as JSON.
            </DialogDescription>
          </DialogHeader>
          <Textarea
            className="h-72 font-mono text-xs"
            value={jsonDraft}
            onChange={(e) => setJsonDraft(e.target.value)}
          />
          <DialogFooter>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => {
                try {
                  const parsed = JSON.parse(jsonDraft) as RuntimeLayoutConfig;
                  setLayout(reconcileLayout(spec, parsed));
                  setStatusBanner("Applied imported JSON variant configuration!");
                  setJsonOpen(false);
                } catch (err) {
                  setStatusBanner(
                    `Invalid JSON: ${err instanceof Error ? err.message : String(err)}`
                  );
                }
              }}
            >
              Apply JSON to Running App
            </Button>
            <Button size="sm" variant="outline" onClick={() => setJsonOpen(false)}>
              Close
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function ConditionRowEditor({
  label,
  fields,
  condition,
  defaultField,
  onChange,
}: {
  label: string;
  fields: PackedFieldSpec[];
  condition: RuntimeCondition | null;
  defaultField: string;
  onChange: (next: RuntimeCondition | null) => void;
}) {
  return (
    <div className="flex flex-wrap items-center gap-2 text-xs">
      <label className="flex cursor-pointer items-center gap-1.5 min-w-[110px]">
        <Checkbox
          checked={Boolean(condition)}
          onCheckedChange={(checked) =>
            onChange(
              checked ? { field: defaultField, op: "==", value: "" } : null
            )
          }
        />
        <span>{label}</span>
      </label>
      {condition && (
        <>
          <select
            className="h-7 rounded-md border border-input bg-card px-2 text-xs"
            value={condition.field}
            onChange={(e) => onChange({ ...condition, field: e.target.value })}
          >
            {fields.map((f) => (
              <option key={f.edm_name} value={f.edm_name}>
                {f.label}
              </option>
            ))}
          </select>
          <select
            className="h-7 rounded-md border border-input bg-card px-2 text-xs"
            value={condition.op}
            onChange={(e) => onChange({ ...condition, op: e.target.value as CompareOp })}
          >
            {COMPARE_OPS.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
          <Input
            className="h-7 w-32 text-xs"
            value={condition.value}
            onChange={(e) => onChange({ ...condition, value: e.target.value })}
            placeholder="Value"
          />
        </>
      )}
    </div>
  );
}
