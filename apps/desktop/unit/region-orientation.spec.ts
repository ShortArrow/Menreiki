import { expect, test } from "@playwright/test";
import {
  choosableOrientation,
  loadedScope,
  orientationOf,
  reachesPage,
  regionPolicyRule,
  savedScope,
  sizesDiffer,
} from "../src/regionRule";
import type { ImageSize } from "../src/types";

// Specification: docs/PRD.jp.md 12.7, the sentences on portrait and landscape
// pages.

const A4: ImageSize = [2480, 3508];
const A4_WIDE: ImageSize = [3508, 2480];
const A3_WIDE: ImageSize = [4961, 3508];

test("wider than tall is landscape, a square is portrait, no size is neither", () => {
  expect(orientationOf(A4_WIDE)).toBe("landscape");
  expect(orientationOf(A4)).toBe("portrait");
  expect(orientationOf([100, 100])).toBe("portrait");
  for (const unknown of [null, undefined, [0, 5], [5, 0]])
    expect(orientationOf(unknown as ImageSize | null)).toBeNull();
});

test("the orientation is offered only when the document has both", () => {
  expect(choosableOrientation(0, [A4, A4_WIDE])).toBe("portrait");
  expect(choosableOrientation(1, [A4, A4_WIDE])).toBe("landscape");
  expect(choosableOrientation(0, [A4, A4])).toBeNull();
  expect(choosableOrientation(1, [A4, null, A4_WIDE])).toBeNull();
  expect(choosableOrientation(0, [])).toBeNull();
});

test("a region reaches the pages of its orientation only", () => {
  const sizes = [A4, A4_WIDE, A4];
  const reached = (scope: Parameters<typeof reachesPage>[0]) =>
    [0, 1, 2].filter((page) => reachesPage(scope, page, sizes));

  expect(reached("portrait")).toEqual([0, 2]);
  expect(reached("landscape")).toEqual([1]);
  expect(reached("all")).toEqual([0, 1, 2]);
  expect(reached(2)).toEqual([2]);
});

test("the policy carries the orientation as a word and the drawn position", () => {
  const rect = { x: 1, y: 2, width: 3, height: 4 };

  expect(
    regionPolicyRule(
      { rect, action: "mask", scope: "landscape", drawnOn: 1, pageSize: null },
      [A4, A4_WIDE],
    ),
  ).toEqual({
    match: { region: rect, pages: "landscape" },
    action: { type: "mask" },
  });
});

test("a scope is saved and loaded as it was, and an older file loads as before", () => {
  for (const scope of ["all", "portrait", "landscape", 0, 3] as const)
    expect(loadedScope(savedScope(scope))).toBe(scope);

  expect(savedScope("portrait").page).toBeNull();
  expect(loadedScope({ page: null })).toBe("all");
  expect(loadedScope({ page: 0 })).toBe(0);
});

test("pages of one orientation and different sizes are noticed", () => {
  expect(sizesDiffer("landscape", [A4, A4_WIDE, A3_WIDE])).toBe(true);
  expect(sizesDiffer("portrait", [A4, A4_WIDE, A3_WIDE])).toBe(false);
  expect(sizesDiffer("landscape", [A4, A4_WIDE, A4_WIDE])).toBe(false);
});
