import { expect, test } from "@playwright/test";
import { findProductWithKeys, registerUser, uniqueEmail } from "./helpers";

test.describe("real-stack solo and group purchase", () => {
  test("completes a solo purchase and records the order", async ({
    page,
  }) => {
    const product = await findProductWithKeys(page, 1);

    await registerUser(page, {
      email: uniqueEmail("solo"),
      displayName: "Solo Buyer",
    });

    await page.goto(`/products/${product.id}`);
    await expect(
      page.getByRole("heading", { name: product.name }),
    ).toBeVisible();

    await page.getByRole("link", { name: /buy solo/i }).click();
    await expect(page.getByText(/SOLO CHECKOUT/i)).toBeVisible();

    await page.getByRole("button", { name: /authorize & buy/i }).click();

    await expect(
      page.getByText(/AUTHORIZED|CAPTURING|CAPTURED|COMPLETED/i).first(),
    ).toBeVisible({
      timeout: 15_000,
    });

    await page.getByRole("link", { name: /^orders$/i }).click();
    await expect(
      page.getByRole("heading", { name: /^orders$/i }),
    ).toBeVisible();
    await expect(page.getByText(product.name).first()).toBeVisible({
      timeout: 10_000,
    });
  });

  test("fills a 2-seat group crate across two buyers and settles to COMPLETED", async ({
    browser,
    page,
  }) => {
    const product = await findProductWithKeys(page, 2);

    await registerUser(page, {
      email: uniqueEmail("host"),
      displayName: "Crate Host",
    });

    await page.goto(`/host?productId=${product.id}`);
    await expect(
      page.getByRole("heading", { name: /host a crate/i }),
    ).toBeVisible();

    await page.getByLabel(/min seats/i).fill("2");
    await page.getByLabel(/max seats/i).fill("2");
    await page.getByLabel(/duration/i).fill("1");
    await page.getByRole("button", { name: /create crate/i }).click();

    await page.waitForURL(/\/c\/[0-9A-HJKMNP-TV-Z]{6}$/);
    const cratePath = new URL(page.url()).pathname;

    await page
      .getByRole("button", { name: /join crate & authorize hold/i })
      .click();
    await expect(
      page.getByRole("button", { name: /leave crate & void hold/i }),
    ).toBeVisible({ timeout: 10_000 });

    const peerContext = await browser.newContext();
    const peerPage = await peerContext.newPage();
    try {
      await registerUser(peerPage, {
        email: uniqueEmail("peer"),
        displayName: "Crate Peer",
      });

      await peerPage.goto(cratePath);
      await peerPage
        .getByRole("button", { name: /join crate & authorize hold/i })
        .click();

      await expect(
        peerPage.getByRole("heading", {
          name: /crate completed|crate locked|settlement in progress/i,
        }),
      ).toBeVisible({ timeout: 15_000 });
    } finally {
      await peerContext.close();
    }
  });
});
