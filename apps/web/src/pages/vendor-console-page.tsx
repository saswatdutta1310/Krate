import { useCallback, useEffect, useState, type FormEvent } from "react";
import { ApiError, apiClient, toApiError } from "@/api/client";
import type { components } from "@/api/schema";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { InventoryPanel } from "@/components/vendor/inventory-panel";
import { StaleConflictDialog } from "@/components/vendor/stale-conflict-dialog";
import { TierEditor } from "@/components/vendor/tier-editor";
import { useAuth } from "@/lib/auth-context";

type ProductSummary = components["schemas"]["ProductSummary"];
type ProductDetail = components["schemas"]["ProductDetail"];

interface ProductEditFormState {
  name: string;
  summary: string;
  description: string;
  category: string;
}

export function VendorConsolePage() {
  const { user } = useAuth();
  const [products, setProducts] = useState<ProductSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [selectedDetail, setSelectedDetail] = useState<ProductDetail | null>(null);
  const [loadedVersion, setLoadedVersion] = useState<number>(1);
  const [editForm, setEditForm] = useState<ProductEditFormState>({
    name: "",
    summary: "",
    description: "",
    category: "",
  });

  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [savingEdit, setSavingEdit] = useState(false);
  const [saveMessage, setSaveMessage] = useState<string | null>(null);

  const [conflictOpen, setConflictOpen] = useState(false);
  const [conflictMessage, setConflictMessage] = useState("");
  const [reloadingConflict, setReloadingConflict] = useState(false);

  const [creating, setCreating] = useState(false);
  const [newSlug, setNewSlug] = useState("");
  const [newName, setNewName] = useState("");
  const [newSummary, setNewSummary] = useState("");
  const [newCategory, setNewCategory] = useState("cli-tools");

  const selectProduct = useCallback((item: ProductSummary) => {
    setSelectedId(item.id);
    setLoadedVersion(item.version);
    setEditForm({
      name: item.name,
      summary: item.summary,
      description: item.summary,
      category: item.category,
    });
    setSelectedDetail({
      ...item,
      description: item.summary,
      available_keys: 0,
    });
    setSaveMessage(null);
  }, []);

  const loadProducts = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.GET(
        "/vendor/products",
        {
          params: { query: { limit: 20 } },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      setProducts(data.items);
      const first = data.items[0];
      if (first && !selectedId) {
        selectProduct(first);
      }
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Failed to load vendor products.",
      );
    } finally {
      setLoading(false);
    }
  }, [selectedId, selectProduct]);

  useEffect(() => {
    if (user?.is_vendor) {
      void loadProducts();
    } else {
      setLoading(false);
    }
  }, [user, loadProducts]);

  async function handleCreateProduct(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!newSlug.trim() || !newName.trim() || !newSummary.trim()) {
      return;
    }
    setCreating(true);
    setError(null);
    try {
      const { data, error: apiErr, response } = await apiClient.POST(
        "/vendor/products",
        {
          body: {
            slug: newSlug.trim(),
            name: newName.trim(),
            summary: newSummary.trim(),
            description: newSummary.trim(),
            category: newCategory.trim() || "cli-tools",
          },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      setProducts((prev) => [data, ...prev]);
      selectProduct(data);
      setNewSlug("");
      setNewName("");
      setNewSummary("");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to create product.");
    } finally {
      setCreating(false);
    }
  }

  async function handleSaveEdit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!selectedId) {
      return;
    }
    setSavingEdit(true);
    setSaveMessage(null);
    setError(null);

    try {
      const { data, error: apiErr, response } = await apiClient.PATCH(
        "/vendor/products/{productId}",
        {
          params: { path: { productId: selectedId } },
          headers: { "If-Match": `v${loadedVersion}` },
          body: {
            name: editForm.name.trim(),
            summary: editForm.summary.trim(),
            description: editForm.description.trim(),
            category: editForm.category.trim(),
          },
        },
      );
      if (response.status === 409) {
        const parsed = toApiError(apiErr, response);
        setConflictMessage(parsed.detail);
        setConflictOpen(true);
        return;
      }
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      setSelectedDetail(data);
      setLoadedVersion(data.version);
      setProducts((prev) => prev.map((p) => (p.id === data.id ? data : p)));
      setSaveMessage(`Saved product metadata (v${data.version}).`);
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        setConflictMessage(err.detail);
        setConflictOpen(true);
      } else {
        setError(err instanceof Error ? err.message : "Failed to update product.");
      }
    } finally {
      setSavingEdit(false);
    }
  }

  async function reloadLatestFromServer(keepEdits: boolean) {
    if (!selectedId) {
      return;
    }
    setReloadingConflict(true);
    try {
      const { data, error: apiErr, response } = await apiClient.GET(
        "/vendor/products",
        {
          params: { query: { limit: 20 } },
        },
      );
      if (apiErr || !data) {
        throw toApiError(apiErr, response);
      }
      setProducts(data.items);
      const latest = data.items.find((item) => item.id === selectedId);
      if (latest) {
        setLoadedVersion(latest.version);
        if (!keepEdits) {
          setEditForm({
            name: latest.name,
            summary: latest.summary,
            description: latest.summary,
            category: latest.category,
          });
        }
      }
      setConflictOpen(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to reload product.");
    } finally {
      setReloadingConflict(false);
    }
  }

  if (user && !user.is_vendor) {
    return (
      <div className="mx-auto max-w-md space-y-3 rounded-lg border border-border bg-surface p-6">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-status-warn">
          403 // VENDOR ACCESS REQUIRED
        </p>
        <p className="text-sm text-ink-muted">
          Your account is not registered as a vendor.
        </p>
      </div>
    );
  }

  return (
    <div className="space-y-6">
      <div className="border-b border-border pb-4">
        <p className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
          VENDOR CONSOLE // PRODUCTS & TIERS
        </p>
        <h1 className="mt-1 text-xl font-semibold tracking-tight text-ink">
          Vendor workbench
        </h1>
      </div>

      {error && (
        <div
          role="alert"
          className="rounded-md border border-status-danger/40 bg-status-danger-soft px-3 py-2 text-xs text-ink"
        >
          {error}
        </div>
      )}

      {loading ? (
        <div
          role="status"
          className="rounded-lg border border-border bg-surface p-8 text-center font-mono-tabular text-xs uppercase tracking-wider text-ink-muted"
        >
          LOADING VENDOR PRODUCTS...
        </div>
      ) : (
        <div className="grid gap-6 lg:grid-cols-3">
          <div className="space-y-4">
            <div className="space-y-2 rounded-lg border border-border bg-surface p-4">
              <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
                YOUR PRODUCTS ({products.length})
              </h2>
              <ul className="space-y-1.5">
                {products.map((item) => (
                  <li key={item.id}>
                    <button
                      type="button"
                      onClick={() => selectProduct(item)}
                      className={`w-full rounded-md border px-3 py-2 text-left transition-colors duration-150 ${
                        selectedId === item.id
                          ? "border-accent bg-accent-soft"
                          : "border-border bg-sunken hover:border-border-strong"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="truncate text-sm font-medium text-ink">
                          {item.name}
                        </span>
                        <Badge
                          variant={item.state === "published" ? "ok" : "neutral"}
                        >
                          {item.state}
                        </Badge>
                      </div>
                      <div className="mt-0.5 font-mono-tabular text-[11px] text-ink-subtle">
                        {item.slug} · v{item.version}
                      </div>
                    </button>
                  </li>
                ))}
              </ul>
            </div>

            <form
              onSubmit={(e) => {
                void handleCreateProduct(e);
              }}
              className="space-y-3 rounded-lg border border-border bg-surface p-4"
            >
              <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
                NEW DRAFT PRODUCT
              </h2>
              <div className="space-y-1">
                <Label htmlFor="new-slug">Slug</Label>
                <Input
                  id="new-slug"
                  value={newSlug}
                  onChange={(e) => setNewSlug(e.target.value)}
                  placeholder="my-cli-tool"
                  className="font-mono-tabular"
                />
              </div>
              <div className="space-y-1">
                <Label htmlFor="new-name">Name</Label>
                <Input
                  id="new-name"
                  value={newName}
                  onChange={(e) => setNewName(e.target.value)}
                  placeholder="My CLI Tool"
                />
              </div>
              <div className="space-y-1">
                <Label htmlFor="new-summary">Summary</Label>
                <Input
                  id="new-summary"
                  value={newSummary}
                  onChange={(e) => setNewSummary(e.target.value)}
                  placeholder="Fast local analyzer"
                />
              </div>
              <div className="space-y-1">
                <Label htmlFor="new-category">Category</Label>
                <Input
                  id="new-category"
                  value={newCategory}
                  onChange={(e) => setNewCategory(e.target.value)}
                />
              </div>
              <Button type="submit" size="sm" className="w-full" disabled={creating}>
                {creating ? "Creating..." : "Create draft"}
              </Button>
            </form>
          </div>

          <div className="space-y-6 lg:col-span-2">
            {selectedDetail ? (
              <>
                <form
                  onSubmit={(e) => {
                    void handleSaveEdit(e);
                  }}
                  className="space-y-4 rounded-lg border border-border bg-surface p-4"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3">
                    <div>
                      <h2 className="font-mono-tabular text-xs uppercase tracking-wider text-ink-muted">
                        PRODUCT METADATA · v{loadedVersion}
                      </h2>
                    </div>
                    <Badge
                      variant={
                        selectedDetail.state === "published" ? "ok" : "warn"
                      }
                    >
                      {selectedDetail.state}
                    </Badge>
                  </div>

                  {saveMessage && (
                    <p
                      role="status"
                      className="font-mono-tabular text-xs text-status-ok"
                    >
                      {saveMessage}
                    </p>
                  )}

                  <div className="grid gap-3 sm:grid-cols-2">
                    <div className="space-y-1">
                      <Label htmlFor="edit-name">Product name</Label>
                      <Input
                        id="edit-name"
                        value={editForm.name}
                        onChange={(e) =>
                          setEditForm((prev) => ({
                            ...prev,
                            name: e.target.value,
                          }))
                        }
                      />
                    </div>
                    <div className="space-y-1">
                      <Label htmlFor="edit-category">Category</Label>
                      <Input
                        id="edit-category"
                        value={editForm.category}
                        onChange={(e) =>
                          setEditForm((prev) => ({
                            ...prev,
                            category: e.target.value,
                          }))
                        }
                      />
                    </div>
                  </div>

                  <div className="space-y-1">
                    <Label htmlFor="edit-summary">Summary</Label>
                    <Input
                      id="edit-summary"
                      value={editForm.summary}
                      onChange={(e) =>
                        setEditForm((prev) => ({
                          ...prev,
                          summary: e.target.value,
                        }))
                      }
                    />
                  </div>

                  <div className="flex justify-end">
                    <Button type="submit" size="sm" disabled={savingEdit}>
                      {savingEdit ? "Saving..." : "Save product"}
                    </Button>
                  </div>
                </form>

                <TierEditor
                  key={selectedDetail.id}
                  productId={selectedDetail.id}
                  activePriceVersion={selectedDetail.active_price_version}
                  onSaved={(pv) => {
                    setSelectedDetail((prev) =>
                      prev ? { ...prev, active_price_version: pv } : prev,
                    );
                  }}
                />

                <InventoryPanel
                  product={selectedDetail}
                  onPublished={(updated) => {
                    setSelectedDetail(updated);
                    setLoadedVersion(updated.version);
                    setProducts((prev) =>
                      prev.map((p) => (p.id === updated.id ? updated : p)),
                    );
                  }}
                />
              </>
            ) : (
              <div className="rounded-lg border border-border bg-surface p-8 text-center text-sm text-ink-muted">
                Select or create a product to edit its metadata and price tiers.
              </div>
            )}
          </div>
        </div>
      )}

      <StaleConflictDialog
        open={conflictOpen}
        loadedVersion={loadedVersion}
        message={conflictMessage}
        reloading={reloadingConflict}
        onKeepEditsAndReload={() => void reloadLatestFromServer(true)}
        onDiscardAndReload={() => void reloadLatestFromServer(false)}
        onCancel={() => setConflictOpen(false)}
      />
    </div>
  );
}
