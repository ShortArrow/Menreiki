import { fitRect } from "./geometry";
import type { ImageSize, Orientation, PolicyRule, Rect } from "./types";

export type RegionScope = "all" | Orientation | number;

type Sizes = (ImageSize | null)[];

export function orientationOf(
  size: ImageSize | null | undefined,
): Orientation | null {
  if (!size || size[0] === 0 || size[1] === 0) return null;
  return size[0] > size[1] ? "landscape" : "portrait";
}

/// 0-based indexes of the pages with this orientation.
export function pagesOf(orientation: Orientation, sizes: Sizes): number[] {
  return sizes.flatMap((size, index) =>
    orientationOf(size) === orientation ? [index] : [],
  );
}

export function reachesPage(
  scope: RegionScope,
  page: number,
  sizes: Sizes,
): boolean {
  if (scope === "all") return true;
  if (typeof scope === "number") return scope === page;
  return orientationOf(sizes[page]) === scope;
}

/// The orientation of `page` when the document has pages of both, else null.
export function choosableOrientation(
  page: number,
  sizes: Sizes,
): Orientation | null {
  const mixed =
    pagesOf("portrait", sizes).length > 0 &&
    pagesOf("landscape", sizes).length > 0;
  return mixed ? orientationOf(sizes[page]) : null;
}

export function sizesDiffer(orientation: Orientation, sizes: Sizes): boolean {
  const distinct = new Set(
    pagesOf(orientation, sizes).map((page) => String(sizes[page])),
  );
  return distinct.size > 1;
}

export function savedScope(scope: RegionScope): {
  page: number | null;
  orientation: Orientation | null;
} {
  return {
    page: typeof scope === "number" ? scope : null,
    orientation: scope === "portrait" || scope === "landscape" ? scope : null,
  };
}

export function loadedScope(saved: {
  page: number | null;
  orientation?: Orientation | null;
}): RegionScope {
  return saved.page ?? saved.orientation ?? "all";
}

export interface RegionRule {
  rect: Rect;
  action: "erase" | "mask";
  /** "all", an orientation, or the 0-based page index the rule is limited to. */
  scope: RegionScope;
  /** 0-based page the rectangle was drawn on, for thumbnails. */
  drawnOn: number;
  /// Size of the image `rect` is measured on. Null for a region on more
  /// than one page and when unknown. The region then keeps its pixel position.
  pageSize: ImageSize | null;
}

export function regionPolicyRule(
  region: RegionRule,
  sizes: (ImageSize | null)[],
): PolicyRule {
  return {
    match: {
      region:
        typeof region.scope === "number"
          ? fitRect(region.rect, region.pageSize, sizes[region.scope])
          : region.rect,
      pages:
        typeof region.scope === "number" ? [region.scope + 1] : region.scope,
    },
    action: region.action === "mask" ? { type: "mask" } : { type: "remove" },
  };
}
