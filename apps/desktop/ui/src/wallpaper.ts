// Pictures of the phone's home and lock screen, and how much to darken the
// home picture so the text above it stays readable.

import { useEffect, useState } from "react";
import { wallpapers } from "./bridge";

export type Wallpaper = { home: string; lock: string; shade: number };

/** Brightest the darkened picture may get, 0 to 255: white text needs this. */
const MAX_BRIGHTNESS = 82;
const MIN_SHADE = 0.4;

let cache: { key: string; wallpaper: Wallpaper | null } | null = null;

/** Null while loading, or when the phone does not share its pictures. */
export function useWallpaper(peer: string, id: string): Wallpaper | null {
  const key = id && `${peer}/${id}`;
  const [, redraw] = useState(0);
  useEffect(() => {
    if (!key || cache?.key === key) return;
    let current = true;
    load().then(
      (wallpaper) => {
        if (!current) return;
        cache = { key, wallpaper };
        redraw((count) => count + 1);
      },
      // Only decoration: the window keeps its own colours.
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [key]);
  // While a new picture loads, the old one of the same phone stays.
  return key && cache?.key.startsWith(`${peer}/`) ? cache.wallpaper : null;
}

async function load(): Promise<Wallpaper | null> {
  const { home, lock } = await wallpapers();
  if (!home) return null;
  const url = (data: string) => `data:image/webp;base64,${data}`;
  return {
    home: url(home),
    lock: url(lock || home),
    shade: await shadeFor(url(home)),
  };
}

/** Part of black to lay over the picture, from its brightest areas. */
async function shadeFor(source: string): Promise<number> {
  const image = new Image();
  image.src = source;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = 18;
  canvas.height = 40;
  const context = canvas.getContext("2d");
  if (!context) return 0.7;
  context.drawImage(image, 0, 0, canvas.width, canvas.height);
  const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
  const levels: number[] = [];
  for (let i = 0; i < data.length; i += 4) {
    levels.push(0.21 * data[i] + 0.72 * data[i + 1] + 0.07 * data[i + 2]);
  }
  levels.sort((a, b) => a - b);
  const bright = levels[Math.floor(levels.length * 0.97)];
  return Math.max(MIN_SHADE, 1 - MAX_BRIGHTNESS / Math.max(bright, 1));
}
