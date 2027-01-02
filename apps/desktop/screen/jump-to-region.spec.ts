import { expect, test, type Page } from "@playwright/test";

// Specification: the label of the button itself, "Click to jump to this
// region" (review.jumpToRegion). The PRD says nothing about jumping, so how
// the page moves there (smoothly, centred) is 未規定; only that the region is
// in view afterwards is checked.

const WIDTH = 2480;
const HEIGHT = 3508;
const PAGES = 3;

const region = (page: number, y: number) => ({
  rect: { x: 400, y, width: 800, height: 60 },
  action: "mask",
  page,
  drawn_on: page,
  page_size: [WIDTH, HEIGHT],
});

const REGIONS = [region(0, 3200), region(2, 3200), region(2, 1700)];
const [FAR_DOWN_PAGE_1, FAR_DOWN_PAGE_3, MIDDLE_OF_PAGE_3] = [0, 1, 2];

/// `answerTime` is how long, in milliseconds, the app takes to say where a
/// page image is. The page area is empty during that time.
async function openProject(page: Page, answerTime = 30) {
  await page.route("http://pages.test/**", async (route) => {
    await route.fulfill({
      contentType: "image/svg+xml",
      body: `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${HEIGHT}"><rect width="100%" height="100%" fill="white"/></svg>`,
    });
  });
  await page.addInitScript(
    ({ regions, pages, size, answerTime }) => {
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
          pageCount: pages,
          analyzed: true,
        }),
        load_review_decisions: () => ({
          findings: [],
          texts: [],
          regions,
          align_overrides: [],
        }),
        page_image_sizes: () => Array.from({ length: pages }, () => size),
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
      Object.assign(window, {
        __TAURI_INTERNALS__: {
          transformCallback: () => 1,
          convertFileSrc: (path: string) => `http://pages.test/${path}`,
          invoke: async (command: string, args: unknown) => {
            await new Promise((done) => setTimeout(done, answerTime));
            return answers[command]?.(args) ?? null;
          },
        },
        __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} },
      });
    },
    { regions: REGIONS, pages: PAGES, size: [WIDTH, HEIGHT], answerTime },
  );
  await page.goto("/");
  await page.getByRole("button", { name: /understand/i }).click();
  await expect(page.locator(".region-rect")).toHaveCount(1);
}

const choose = (page: Page, index: number) =>
  page.locator(".rule-entry.region .rule-target").nth(index).click();

const turnTo = (page: Page, index: number) =>
  page.locator(".page-list button").nth(index).click();

async function magnify(page: Page) {
  for (let i = 0; i < 5; i++)
    await page.getByRole("button", { name: "Zoom in" }).click();
}

/// The region lies wholly inside the visible part of the page area.
async function expectInView(page: Page, pageNumber: number, y: number) {
  await expect(page.getByAltText(`page ${pageNumber}`, { exact: true })).toBeVisible();
  const place = page.locator(`.region-rect[y="${y}"]`);
  await expect
    .poll(async () => {
      const area = (await page.locator(".page-stage-wrap").boundingBox())!;
      const box = await place.boundingBox();
      if (!box) return "not drawn";
      if (box.y < area.y) return "above the visible part";
      if (box.y + box.height > area.y + area.height)
        return "below the visible part";
      return "in view";
    })
    .toBe("in view");
}

test("choosing a region on another page brings it into view", async ({ page }) => {
  await openProject(page);

  await choose(page, FAR_DOWN_PAGE_3);

  await expectInView(page, 3, 3200);
});

test("a page that is slow to appear is waited for", async ({ page }) => {
  await openProject(page, 500);

  await choose(page, FAR_DOWN_PAGE_3);

  await expectInView(page, 3, 3200);
});

test("choosing another region while its page is still loading brings that one into view", async ({
  page,
}) => {
  await openProject(page, 500);

  await choose(page, FAR_DOWN_PAGE_3);
  await expect(page.locator(".page-stage")).toHaveCount(0);
  await choose(page, MIDDLE_OF_PAGE_3);

  await expectInView(page, 3, 1700);
});

test("going back to a region while another page is still loading brings it into view", async ({
  page,
}) => {
  await openProject(page);
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  // The page is asked for again under a new address, so that the copy made
  // for the thumbnail does not answer at once.
  await page.route(/page-2\?held/, async (route) => {
    await held;
    await route.fallback();
  });
  await page.evaluate(() => {
    const internals = (window as any).__TAURI_INTERNALS__;
    const plain = internals.convertFileSrc;
    internals.convertFileSrc = (path: string) =>
      path === "page-2" ? `${plain(path)}?held` : plain(path);
  });
  await turnTo(page, 2);
  const loading = page.getByAltText("page 3", { exact: true });
  await expect(loading).toHaveAttribute("src", /held/);
  await expect(loading).toHaveJSProperty("complete", false);

  await choose(page, FAR_DOWN_PAGE_1);

  await expectInView(page, 1, 3200);
  release();
});

test("choosing the same region again after turning the page by hand brings it into view", async ({
  page,
}) => {
  await openProject(page);
  await choose(page, FAR_DOWN_PAGE_1);
  await expectInView(page, 1, 3200);
  await turnTo(page, 1);
  await turnTo(page, 0);
  await expect(page.locator(".region-rect")).toHaveCount(1);

  await choose(page, FAR_DOWN_PAGE_1);

  await expectInView(page, 1, 3200);
});

test("choosing a region on the same page of a magnified view brings it into view", async ({
  page,
}) => {
  await openProject(page);
  await magnify(page);

  await choose(page, FAR_DOWN_PAGE_1);

  await expectInView(page, 1, 3200);
});

test("choosing a region on another page from a magnified view brings it into view", async ({
  page,
}) => {
  await openProject(page, 1200);
  await magnify(page);

  await choose(page, FAR_DOWN_PAGE_3);

  await expectInView(page, 3, 3200);
});

test("turning the page by hand after a jump starts at the top", async ({ page }) => {
  await openProject(page);
  await choose(page, FAR_DOWN_PAGE_3);
  await page.getByAltText("page 3", { exact: true }).waitFor();

  await turnTo(page, 0);
  await expect(page.getByAltText("page 1", { exact: true })).toBeVisible();
  await page.waitForTimeout(800);

  expect(await page.locator(".page-stage-wrap").evaluate((e) => e.scrollTop)).toBe(0);
});
