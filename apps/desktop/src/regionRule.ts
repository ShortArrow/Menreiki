import { fitRect } from "./geometry";
import type { ImageSize, PolicyRule, Rect } from "./types";

export interface RegionRule {
  rect: Rect;
  action: "erase" | "mask";
  /** "all" or the 0-based page index the rule is limited to. */
  scope: "all" | number;
  /** 0-based page the rectangle was drawn on, for thumbnails. */
  drawnOn: number;
  /// Size of the image `rect` is measured on. Null for a region on all pages
  /// and when unknown. The region then keeps its pixel position.
  pageSize: ImageSize | null;
}

export function regionPolicyRule(
  region: RegionRule,
  sizes: (ImageSize | null)[],
): PolicyRule {
  return {
    match: {
      region:
        region.scope === "all"
          ? region.rect
          : fitRect(region.rect, region.pageSize, sizes[region.scope]),
      pages: region.scope === "all" ? "all" : [region.scope + 1],
    },
    action: region.action === "mask" ? { type: "mask" } : { type: "remove" },
  };
}
