import { mkdir, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const workspace = fileURLToPath(new URL("../", import.meta.url));
const pluginsRoot = join(workspace, "plugins");

/**
 * Scheme A: Modern launcher glossy gradient (Raycast / macOS App Icon style).
 * Full-bleed 64x64 canvas designed for EntityIcon's `border-radius: 23%` clip.
 */
const officialPluginIcons = [
  {
    dir: "calc-pad",
    grad: ["#fb923c", "#ea580c"],
    glyph: `
    <rect x="15" y="13" width="34" height="38" rx="7" fill="#ffffff" fill-opacity="0.3"/>
    <rect x="21" y="20" width="14" height="3.6" rx="1.8" fill="#ffffff" fill-opacity="0.88"/>
    <circle cx="41" cy="21.8" r="2.2" fill="#ffffff" fill-opacity="0.88"/>
    <rect x="21" y="31" width="22" height="4.5" rx="2.25" fill="#ffffff"/>
    <rect x="21" y="39" width="22" height="4.5" rx="2.25" fill="#ffffff"/>`,
  },
  {
    dir: "clipboard",
    grad: ["#6366f1", "#4338ca"],
    glyph: `
    <rect x="21" y="12" width="22" height="7.5" rx="3.75" fill="#ffffff"/>
    <rect x="15" y="17" width="34" height="34" rx="7" fill="#ffffff" fill-opacity="0.3"/>
    <rect x="22" y="27" width="20" height="4" rx="2" fill="#ffffff"/>
    <rect x="22" y="35" width="14" height="4" rx="2" fill="#ffffff" fill-opacity="0.86"/>
    <circle cx="40" cy="37" r="2.2" fill="#ffffff"/>`,
  },
  {
    dir: "dev-utils",
    grad: ["#22d3ee", "#0e7490"],
    glyph: `
    <rect x="12" y="16" width="40" height="32" rx="8" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M24.5 24.5L17.5 32L24.5 39.5" stroke="#ffffff" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M39.5 24.5L46.5 32L39.5 39.5" stroke="#ffffff" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M34.5 22L29.5 42" stroke="#ffffff" stroke-width="4" stroke-linecap="round" stroke-opacity="0.9"/>`,
  },
  {
    dir: "developer-tools",
    grad: ["#a78bfa", "#6d28d9"],
    glyph: `
    <path d="M32 12L49 21.5V42.5L32 52L15 42.5V21.5L32 12Z" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M32 12L49 21.5L32 31L15 21.5L32 12Z" fill="#ffffff" fill-opacity="0.28"/>
    <path d="M34 20L24.5 33.5H31.8L30 44L39.5 30.5H32.2L34 20Z" fill="#ffffff"/>`,
  },
  {
    dir: "ip",
    grad: ["#38bdf8", "#0284c7"],
    glyph: `
    <circle cx="32" cy="32" r="19" fill="#ffffff" fill-opacity="0.3"/>
    <circle cx="32" cy="32" r="12" stroke="#ffffff" stroke-width="3" stroke-opacity="0.55"/>
    <circle cx="32" cy="32" r="5.5" fill="#ffffff"/>
    <circle cx="45" cy="20" r="3.5" fill="#ffffff"/>
    <path d="M36 28L42.5 22.5" stroke="#ffffff" stroke-width="3" stroke-linecap="round"/>`,
  },
  {
    dir: "json-editor",
    grad: ["#34d399", "#047857"],
    glyph: `
    <rect x="13" y="13" width="38" height="38" rx="9" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M26 20C22.5 20 21.5 22 21.5 25V27.8C21.5 30 20 31.5 18 32C20 32.5 21.5 34 21.5 36.2V39C21.5 42 22.5 44 26 44" stroke="#ffffff" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M38 20C41.5 20 42.5 22 42.5 25V27.8C42.5 30 44 31.5 46 32C44 32.5 42.5 34 42.5 36.2V39C42.5 42 41.5 44 38 44" stroke="#ffffff" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/>
    <circle cx="32" cy="27.5" r="2.6" fill="#ffffff"/>
    <circle cx="32" cy="36.5" r="2.6" fill="#ffffff"/>`,
  },
  {
    dir: "kill",
    grad: ["#fb7185", "#be123c"],
    glyph: `
    <circle cx="32" cy="32" r="19" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M23.5 21.5C19 24.8 17.2 30.8 19.2 36.4C21.2 42 26.3 45.5 32 45.5C37.7 45.5 42.8 42 44.8 36.4C46.8 30.8 45 24.8 40.5 21.5" stroke="#ffffff" stroke-width="4.4" stroke-linecap="round"/>
    <path d="M32 16.5V30.5" stroke="#ffffff" stroke-width="4.6" stroke-linecap="round"/>`,
  },
  {
    dir: "markdown-editor",
    grad: ["#60a5fa", "#1d4ed8"],
    glyph: `
    <rect x="12" y="16" width="40" height="32" rx="7" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M18 41V23H22.5L27.5 31L32.5 23H37V41H32.5V30.2L27.5 38L22.5 30.2V41H18Z" fill="#ffffff"/>
    <path d="M44.5 24V38.5M44.5 38.5L40.5 34.5M44.5 38.5L48.5 34.5" stroke="#ffffff" stroke-width="3.6" stroke-linecap="round" stroke-linejoin="round"/>`,
  },
  {
    dir: "projects",
    grad: ["#2dd4bf", "#0f766e"],
    glyph: `
    <path d="M13 21C13 18.2 15.2 16 18 16H27L31 21H46C48.8 21 51 23.2 51 26V43C51 45.8 48.8 48 46 48H18C15.2 48 13 45.8 13 43V21Z" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M23 30.5L29 35.5L23 40.5" stroke="#ffffff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M33.5 40.5H41" stroke="#ffffff" stroke-width="4" stroke-linecap="round"/>`,
  },
  {
    dir: "sdk-demo",
    grad: ["#e879f9", "#a21caf"],
    glyph: `
    <path d="M26 14H38M28.5 14V25.5L17 44C15.8 46 17.2 48.5 19.6 48.5H44.4C46.8 48.5 48.2 46 47 44L35.5 25.5V14" fill="#ffffff" fill-opacity="0.3" stroke="#ffffff" stroke-width="3.6" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M22.5 37H41.5L45 43.2C45.5 44.1 44.8 45.2 43.8 45.2H20.2C19.2 45.2 18.5 44.1 19 43.2L22.5 37Z" fill="#ffffff"/>
    <circle cx="30" cy="31" r="2" fill="#ffffff"/>
    <circle cx="35.5" cy="33.5" r="1.6" fill="#ffffff"/>`,
  },
  {
    dir: "search",
    grad: ["#38bdf8", "#1e40af"],
    glyph: `
    <circle cx="28.5" cy="28.5" r="13.5" fill="#ffffff" fill-opacity="0.3" stroke="#ffffff" stroke-width="4.4"/>
    <path d="M38.5 38.5L48.5 48.5" stroke="#ffffff" stroke-width="5.2" stroke-linecap="round"/>
    <path d="M23 24.5C24.4 22.6 26.5 21.6 29 21.6" stroke="#ffffff" stroke-width="3.2" stroke-linecap="round" stroke-opacity="0.9"/>`,
  },
  {
    dir: "snippets",
    grad: ["#fbbf24", "#b45309"],
    glyph: `
    <path d="M16 13H39L48 22V48C48 49.7 46.7 51 45 51H19C17.3 51 16 49.7 16 48V13Z" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M39 13V22H48L39 13Z" fill="#ffffff" fill-opacity="0.65"/>
    <path d="M33.5 24L24.5 35.5H31.5L30 45L39 33.5H32L33.5 24Z" fill="#ffffff"/>`,
  },
  {
    dir: "translate",
    grad: ["#818cf8", "#6d28d9"],
    glyph: `
    <rect x="12" y="13" width="25" height="25" rx="6.5" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M17.5 21.5H31.5M24.5 17.8V21.5M20 21.5C21 26.2 24 29.8 29 32M29 21.5C28 26.2 25 29.8 20 32" stroke="#ffffff" stroke-width="2.8" stroke-linecap="round"/>
    <rect x="27" y="26" width="25" height="25" rx="6.5" fill="#ffffff"/>
    <path d="M34 45.5L39.5 31.5L45 45.5M36 41H43" stroke="#6d28d9" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"/>`,
  },
  {
    dir: "web-launcher",
    grad: ["#4ade80", "#15803d"],
    glyph: `
    <rect x="13" y="13" width="38" height="38" rx="11" fill="#ffffff" fill-opacity="0.3"/>
    <path d="M25 22H42V39" stroke="#ffffff" stroke-width="4.6" stroke-linecap="round" stroke-linejoin="round"/>
    <path d="M41.5 22.5L22.5 41.5" stroke="#ffffff" stroke-width="4.6" stroke-linecap="round"/>`,
  },
];

function renderSvg({ dir, grad, glyph }) {
  const id = dir.replace(/[^a-z0-9]/gi, "-");
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" fill="none">
  <defs>
    <linearGradient id="bg-${id}" x1="6" y1="4" x2="58" y2="60" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="${grad[0]}"/>
      <stop offset="100%" stop-color="${grad[1]}"/>
    </linearGradient>
    <radialGradient id="gl-${id}" cx="0" cy="0" r="1" gradientUnits="userSpaceOnUse" gradientTransform="translate(18 10) rotate(50) scale(48)">
      <stop offset="0%" stop-color="#ffffff" stop-opacity="0.34"/>
      <stop offset="100%" stop-color="#ffffff" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="sh-${id}" cx="0" cy="0" r="1" gradientUnits="userSpaceOnUse" gradientTransform="translate(32 36) rotate(90) scale(22 22)">
      <stop offset="0%" stop-color="#000000" stop-opacity="0.2"/>
      <stop offset="100%" stop-color="#000000" stop-opacity="0"/>
    </radialGradient>
  </defs>
  <rect width="64" height="64" rx="15" fill="url(#bg-${id})"/>
  <rect width="64" height="64" rx="15" fill="url(#gl-${id})"/>
  <rect x="0.75" y="0.75" width="62.5" height="62.5" rx="14.25" stroke="#ffffff" stroke-opacity="0.24" stroke-width="1.5"/>
  <circle cx="32" cy="36" r="22" fill="url(#sh-${id})"/>
  <g>${glyph}
  </g>
</svg>
`;
}

for (const item of officialPluginIcons) {
  const target = join(pluginsRoot, item.dir, "public", "icon.svg");
  await mkdir(dirname(target), { recursive: true });
  await writeFile(target, renderSvg(item), "utf8");
}

console.log(`Generated ${officialPluginIcons.length} official plugin icons.`);
