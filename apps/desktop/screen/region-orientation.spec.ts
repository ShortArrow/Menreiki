import { expect, test, type Page } from "@playwright/test";

// Specification: docs/PRD.jp.md 12.7, the sentences on portrait and landscape
// pages.

type Size = [number, number];
const TALL: Size = [1240, 1754];
const WIDE: Size = [1754, 1240];
const WIDER: Size = [2481, 1754];

const portraitRegion = {
  rect: { x: 100, y: 1600, width: 900, height: 80 },
  action: "erase",
  page: null,
  orientation: "portrait",
  drawn_on: 0,
  page_size: null,
};

/// Opens a project whose pages have these sizes. What the screen sends to
/// the app is kept in `window.sent`.
async function openProject(
  page: Page,
  sizes: Size[],
  regions: unknown[] = [],
  known: (Size | null)[] = sizes,
) {
  await page.route("http://pages.test/**", async (route) => {
    const index = Number(/page-(\d+)/.exec(route.request().url())![1]);
    const [width, height] = sizes[index];
    await route.fulfill({
      contentType: "image/svg+xml",
      body: `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}"><rect width="100%" height="100%" fill="white"/></svg>`,
    });
  });
  await page.addInitScript(
    ({ regions, sizes, known }) => {
      const answers: Record<string, (args: any) => unknown> = {
        get_config: () => ({
          theme: "light",
          ui_language: "en",
          inference: { base_url: "", model: "" },
        }),
        initial_project: () => ({
          projectDir: "project",
          fileName: "sample.pdf",
          sha256: "0",
          pageCount: sizes.length,
          analyzed: true,
        }),
        load_review_decisions: () => ({
          findings: [],
          texts: [],
          regions,
          align_overrides: [],
        }),
        page_image_sizes: () => known,
        page_image: (args) => `page-${args.pageIndex}`,
        get_project_settings: () => ({}),
        list_detectors: () => [],
        list_findings: () => [],
        list_applied_edits: () => [],
        list_entities: () => [],
        list_dictionary: () => [],
        list_detector_packs: () => [],
        count_matches: () => [],
      };
      const sent: { command: string; args: unknown }[] = [];
      Object.assign(window, {
        sent,
        __TAURI_INTERNALS__: {
          transformCallback: () => 1,
          convertFileSrc: (path: string) => `http://pages.test/${path}`,
          invoke: async (command: string, args: unknown) => {
            sent.push({ command, args: JSON.parse(JSON.stringify(args ?? null)) });
            await new Promise((done) => setTimeout(done, 20));
            return answers[command]?.(args) ?? null;
          },
        },
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} },
      });
    },
    { regions, sizes, known },
  );
  await page.goto("/");
  await page.getByRole("button", { name: /understand/i }).click();
  await expect(page.getByAltText("page 1", { exact: true })).toBeVisible();
}

const toolbar = (page: Page) => page.locator(".viewer-toolbar");
const scopeButton = (page: Page, name: string | RegExp) =>
  toolbar(page).getByRole("button", { name });

async function turnTo(page: Page, index: number) {
  await page.locator(".page-list button").nth(index).click();
  await expect(
    page.getByAltText(`page ${index + 1}`, { exact: true }),
  ).toBeVisible();
}

async function draw(page: Page) {
  const box = (await page.locator(".page-stage").boundingBox())!;
  await page.mouse.move(box.x + 40, box.y + 40);
  await page.mouse.down();
  await page.mouse.move(box.x + 160, box.y + 90, { steps: 5 });
  await page.mouse.up();
}

test("the choice names the orientation of the page shown and counts its pages", async ({
  page,
}) => {
  await openProject(page, [TALL, WIDE, TALL]);
  await scopeButton(page, "Erase").click();

  await expect(scopeButton(page, "All pages")).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(scopeButton(page, "All portrait pages (2)")).toBeVisible();

  await turnTo(page, 1);

  await expect(scopeButton(page, "All landscape pages (1)")).toBeVisible();
  await expect(scopeButton(page, /portrait/)).toHaveCount(0);
});

test("the choice is absent when all pages have one orientation", async ({
  page,
}) => {
  await openProject(page, [TALL, TALL]);
  await scopeButton(page, "Erase").click();

  await expect(scopeButton(page, "This page")).toBeVisible();
  await expect(scopeButton(page, /portrait|landscape/)).toHaveCount(0);
});

test("a region drawn for landscape pages shows on those pages only and is saved so", async ({
  page,
}) => {
  await openProject(page, [TALL, WIDE, TALL, WIDE]);
  await turnTo(page, 1);
  await scopeButton(page, "Erase").click();
  await scopeButton(page, /landscape/).click();
  await draw(page);

  const list = page.locator(".rule-entry.region");
  await expect(list).toContainText("All landscape pages (2)");
  for (const [index, count] of [
    [0, 0],
    [1, 1],
    [2, 0],
    [3, 1],
  ]) {
    await turnTo(page, index);
    await expect(page.locator(".region-rect")).toHaveCount(count);
  }

  await expect
    .poll(() =>
      page.evaluate(() => {
        const saves = (window as any).sent.filter((call: any) =>
          JSON.stringify(call.args).includes('"drawn_on"'),
        );
        return saves.at(-1)?.args.decisions.regions;
      }),
    )
    .toMatchObject([
      { page: null, orientation: "landscape", drawn_on: 1, page_size: null },
    ]);

  await list.getByRole("button", { name: "Preview" }).click();
  await expect(page.locator(".preview-row .page-tag")).toHaveText(["p.2", "p.4"]);
});

test("a saved region on portrait pages loads with its orientation and is jumped to where it was drawn", async ({
  page,
}) => {
  await openProject(page, [TALL, WIDE, TALL], [portraitRegion]);
  await expect(page.locator(".region-rect")).toHaveCount(1);
  await turnTo(page, 1);
  await expect(page.locator(".region-rect")).toHaveCount(0);

  await page.locator(".rule-entry.region .rule-target").click();

  await expect(page.getByAltText("page 1", { exact: true })).toBeVisible();
  await expect(page.locator(".region-rect")).toHaveCount(1);
});

test("pages of one orientation but different sizes bring a notice", async ({
  page,
}) => {
  await openProject(page, [TALL, WIDE, WIDER]);
  await scopeButton(page, "Erase").click();
  await scopeButton(page, /portrait/).click();
  await expect(toolbar(page).getByText(/sizes differ/)).toHaveCount(0);

  await turnTo(page, 1);

  await expect(toolbar(page).getByText(/sizes differ/)).toBeVisible();
  await scopeButton(page, "All pages").click();
  await expect(toolbar(page).getByText(/sizes differ/)).toHaveCount(0);
});

test("the word for the orientation is what apply gets, also when sizes are unknown", async ({
  page,
}) => {
  await openProject(page, [TALL, WIDE], [portraitRegion], [null, null]);
  await expect(page.locator(".rule-entry.region")).toHaveCount(1);

  await page.getByRole("button", { name: /^Apply \(1/ }).click();

  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as any).sent.find((call: any) => call.command === "apply_policy")
            ?.args.policy.rules,
      ),
    )
    .toEqual([
      {
        match: { region: portraitRegion.rect, pages: "portrait" },
        action: { type: "remove" },
      },
    ]);
});

test("a deleted region comes back with its orientation", async ({ page }) => {
  await openProject(page, [TALL, WIDE], [portraitRegion]);
  const list = page.locator(".rule-entry.region");
  await list.getByRole("button", { name: "Delete" }).click();
  await expect(list).toHaveCount(0);

  await page.getByRole("button", { name: "Undo", exact: true }).click();

  await expect(list).toContainText("All portrait pages (1)");
});
