// Renders the macOS menu bar icon from the vector mark in `@pragma-sh/brand`.
//
// Run with `bun run --filter pragma tray-icon` after changing the artwork. The
// output is committed because the Rust build embeds it (`tauri::include_image!`).
//
// It is a template image: macOS keeps only the alpha channel and paints it for
// the current menu bar appearance. Windows and Linux draw the icon as is, on a
// panel of unknown colour, so they use the plated app icon instead.

import { join } from "node:path";

import { CANVAS, MONOCHROME, placedMark } from "@pragma-sh/brand";
import sharp from "sharp";

/** The menu bar draws icons 18pt tall; this is that at 2x. */
const SIZE = 36;
/** Strokes thick enough to survive at 18pt, where the app icon's own would blur. */
const STROKE_SCALE = 2;
/** The whole app-icon mark, with the stacked windows bright enough to read this small. */
const PALETTE = {
  ...MONOCHROME,
  cardStroke: "rgba(255,255,255,0.75)",
  cardStrokeFar: "rgba(255,255,255,0.5)",
};

const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${CANVAS}" height="${CANVAS}" viewBox="0 0 ${CANVAS} ${CANVAS}">${placedMark(
  PALETTE,
  { coverage: 0.97, strokeScale: STROKE_SCALE },
)}</svg>`;

const out = join(import.meta.dirname, "../src-tauri/icons/tray-template.png");
await sharp(Buffer.from(svg)).resize(SIZE, SIZE).png({ compressionLevel: 9 }).toFile(out);
console.log(`wrote ${out}`);
