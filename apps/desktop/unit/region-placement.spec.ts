import { expect, test } from "@playwright/test";
import { fitRect } from "../src/geometry";
import { regionPolicyRule, type RegionRule } from "../src/regionRule";
import type { ImageSize } from "../src/types";

// Specification: docs/PRD.jp.md 13.1, the sentences on drawn regions.

const drawn: RegionRule = {
  rect: { x: 400, y: 1400, width: 800, height: 60 },
  action: "erase",
  scope: 1,
  drawnOn: 1,
  pageSize: [2000, 3000],
};

test("a region on one page follows the saved image of that page", () => {
  const sizes: ImageSize[] = [
    [2000, 3000],
    [1000, 6000],
  ];

  expect(regionPolicyRule(drawn, sizes)).toEqual({
    match: {
      region: { x: 200, y: 2800, width: 400, height: 120 },
      pages: [2],
    },
    action: { type: "remove" },
  });
});

test("a region on one page is unchanged while the image has the size it was drawn on", () => {
  const rule = regionPolicyRule(drawn, [
    [1000, 1500],
    [2000, 3000],
  ]);

  expect(rule.match.region).toEqual(drawn.rect);
});

test("a region keeps its pixel position when the page image cannot be read", () => {
  expect(regionPolicyRule(drawn, [null, null]).match.region).toEqual(
    drawn.rect,
  );
});

test("a rectangle returns to its place when the image goes back to its first size", () => {
  const small = fitRect(drawn.rect, [2000, 3000], [1000, 1500]);

  expect(small).toEqual({ x: 200, y: 700, width: 400, height: 30 });
  expect(fitRect(small, [1000, 1500], [2000, 3000])).toEqual(drawn.rect);
});

// The specification leaves the next two cases undefined (未規定). The tests
// record what happens today: the pixel position stays.
test("a region on all pages keeps its pixel position", () => {
  const rule = regionPolicyRule({ ...drawn, scope: "all", pageSize: null }, [
    [1000, 1500],
    [1000, 1500],
  ]);

  expect(rule.match).toEqual({ region: drawn.rect, pages: "all" });
});

test("a region without a recorded size keeps its pixel position", () => {
  const rule = regionPolicyRule({ ...drawn, pageSize: null }, [
    [1000, 1500],
    [1000, 1500],
  ]);

  expect(rule.match.region).toEqual(drawn.rect);
});
