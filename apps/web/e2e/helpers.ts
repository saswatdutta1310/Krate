import { expect, type Page } from "@playwright/test";

export function uniqueEmail(prefix: string): string {
  const rand = Math.random().toString(36).slice(2, 8);
  return `${prefix}-${Date.now()}-${rand}@example.com`;
}

export async function registerUser(
  page: Page,
  options: { email: string; displayName: string; password?: string },
): Promise<void> {
  const password = options.password ?? "correct-horse-battery-staple";
  await page.goto("/register");
  await page.getByLabel(/display name/i).fill(options.displayName);
  await page.getByLabel(/^email$/i).fill(options.email);
  await page.getByLabel(/password/i).fill(password);
  await page.getByRole("button", { name: /create account/i }).click();
  await expect(page.getByText(options.displayName)).toBeVisible();
}

export async function findProductWithKeys(
  page: Page,
  minKeys: number,
): Promise<{ id: string; name: string }> {
  const listRes = await page.request.get(
    "http://127.0.0.1:8080/api/v1/search?q=Forge+Tool&limit=50",
  );
  expect(listRes.ok()).toBeTruthy();
  const listJson = (await listRes.json()) as {
    items: Array<{ id: string; name: string }>;
  };

  for (const item of listJson.items) {
    const detailRes = await page.request.get(
      `http://127.0.0.1:8080/api/v1/catalog/products/${item.id}`,
    );
    if (!detailRes.ok()) {
      continue;
    }
    const detail = (await detailRes.json()) as {
      id: string;
      name: string;
      available_keys: number;
      active_price_version?: {
        tiers?: Array<{ min_qty: number }>;
      } | null;
    };
    const tiers = detail.active_price_version?.tiers ?? [];
    const lowestMinQty =
      tiers.length > 0 ? Math.min(...tiers.map((t) => t.min_qty)) : Infinity;
    if (detail.available_keys >= minKeys && lowestMinQty <= minKeys) {
      return { id: detail.id, name: detail.name };
    }
  }

  throw new Error(
    `No published product found with at least ${minKeys} available license keys.`,
  );
}
