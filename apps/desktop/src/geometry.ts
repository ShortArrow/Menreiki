import type { ImageSize, Rect } from "./types";

/// Returns a rectangle measured on an image of size `measuredOn` at the same
/// place on an image of size `shown`. Returns it unchanged when either size is
/// unknown.
export function fitRect(
  rect: Rect,
  measuredOn: ImageSize | null | undefined,
  shown: ImageSize | null | undefined,
): Rect {
  if (!measuredOn || !shown) return rect;
  const across = shown[0] / measuredOn[0];
  const down = shown[1] / measuredOn[1];
  return {
    x: rect.x * across,
    y: rect.y * down,
    width: rect.width * across,
    height: rect.height * down,
  };
}
