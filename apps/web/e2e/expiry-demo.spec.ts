import { execFileSync } from "node:child_process";
import { expect, test } from "@playwright/test";
import { findProductWithKeys, registerUser, uniqueEmail } from "./helpers";

test.describe("real-stack expiry and demo mode", () => {
  test("transitions an under-filled crate past deadline to EXPIRED", async ({
    page,
  }) => {
    test.setTimeout(45_000);
    const product = await findProductWithKeys(page, 1);

    await registerUser(page, {
      email: uniqueEmail("exp"),
      displayName: "Expiry Host",
    });

    await page.goto(`/host?productId=${product.id}`);
    await page.getByLabel(/min seats/i).fill("3");
    await page.getByLabel(/max seats/i).fill("5");
    await page.getByLabel(/duration/i).fill("1");
    await page.getByRole("button", { name: /create crate/i }).click();

    await page.waitForURL(/\/c\/[0-9A-HJKMNP-TV-Z]{6}$/);
    const code = new URL(page.url()).pathname.split("/").pop() ?? "";

    // Host claims 1 of 3 required seats
    await page
      .getByRole("button", { name: /join crate & authorize hold/i })
      .click();
    await expect(
      page.getByRole("button", { name: /leave crate & void hold/i }),
    ).toBeVisible({ timeout: 10_000 });

    // Move deadline past the 60s in-flight grace window so the real background worker expires it
    const dbUrl =
      process.env.DATABASE_URL ??
      "postgres://stackcrate:stackcrate@localhost:5432/stackcrate";
    execFileSync(
      "psql",
      [
        dbUrl,
        "-v",
        "ON_ERROR_STOP=1",
        "-c",
        `UPDATE crates SET created_at = clock_timestamp() - interval '10 minutes', expires_at = clock_timestamp() - interval '2 minutes' WHERE code = '${code}';`,
      ],
      { stdio: "pipe" },
    );

    await expect
      .poll(
        async () => {
          await page.reload();
          await expect(page.getByText(/LOADING CRATE/i)).toBeHidden();
          return page
            .getByRole("heading", { name: /crate expired/i })
            .isVisible();
        },
        { timeout: 25_000, intervals: [1500, 2000, 3000] },
      )
      .toBe(true);

    await expect(page.getByText(/no one was charged/i)).toBeVisible();
  });

  test("launches demo mode from landing page and opens X-Ray Break It panel", async ({
    page,
  }) => {
    await page.goto("/");
    await expect(
      page.getByText(
        /you never pay more than the price shown when you join, and the final price may roll down as more seats authorize\./i,
      ),
    ).toBeVisible();

    await page.getByRole("button", { name: /try the demo/i }).click();

    await page.waitForURL(/\/c\/[0-9A-HJKMNP-TV-Z]{6}$/, {
      timeout: 15_000,
    });
    await expect(page.getByText(/guaranteed maximum:/i)).toBeVisible({
      timeout: 10_000,
    });
    await expect(
      page.getByText("PREVIEW ONLY", { exact: true }),
    ).toBeVisible();

    await page.getByRole("button", { name: /x-ray/i }).click();
    await expect(
      page.getByRole("dialog", { name: /x-ray timeline drawer/i }),
    ).toBeVisible();
    await page.getByRole("button", { name: /^break it$/i }).click();
    await expect(
      page.getByText(/duplicate idempotency-key replay/i),
    ).toBeVisible();
  });
});
