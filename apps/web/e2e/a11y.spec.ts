import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { findProductWithKeys } from "./helpers";

const routesToAudit = ["/", "/catalog", "/login", "/register"];

test.describe("accessibility audit", () => {
  for (const route of routesToAudit) {
    test(`has no axe-core violations on ${route}`, async ({ page }) => {
      await page.goto(route);
      await page.waitForLoadState("networkidle");

      const results = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
        .analyze();

      expect(results.violations).toEqual([]);
    });
  }

  test("has no axe-core violations on product detail", async ({ page }) => {
    const product = await findProductWithKeys(page, 1);
    await page.goto(`/products/${product.id}`);
    await page.waitForLoadState("networkidle");

    const results = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
      .analyze();

    expect(results.violations).toEqual([]);
  });

  test("has no axe-core violations in demo crate and X-Ray drawer", async ({
    page,
  }) => {
    await page.goto("/");
    await page.getByRole("button", { name: /try the demo/i }).click();
    await page.waitForURL(/\/c\/[0-9A-HJKMNP-TV-Z]{6}$/, {
      timeout: 15_000,
    });
    await expect(page.getByText(/guaranteed maximum:/i)).toBeVisible({
      timeout: 10_000,
    });

    const crateResults = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
      .analyze();
    expect(crateResults.violations).toEqual([]);

    await page.getByRole("button", { name: /x-ray/i }).click();
    await expect(
      page.getByRole("dialog", { name: /x-ray timeline drawer/i }),
    ).toBeVisible();

    const xrayResults = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
      .analyze();
    expect(xrayResults.violations).toEqual([]);
  });
});
