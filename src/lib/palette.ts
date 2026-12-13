export interface Swatch {
  bg: string;
  strong: string;
  ink: string;
}

export const COLOR_KEYS = ["mint", "peach", "lavender", "sky", "butter", "rose", "sage", "lilac", "apricot", "mist"] as const;
export type ColorKey = (typeof COLOR_KEYS)[number];

const LIGHT: Record<ColorKey, Swatch> = {
  mint: { bg: "#E2F5EB", strong: "#46B086", ink: "#1D5741" },
  peach: { bg: "#FDE7DC", strong: "#E8916A", ink: "#773C20" },
  lavender: { bg: "#ECE7FB", strong: "#8D79DF", ink: "#42338B" },
  sky: { bg: "#E1EEFC", strong: "#5797DE", ink: "#1D4B7C" },
  butter: { bg: "#FAF1D2", strong: "#D2A82E", ink: "#6A500D" },
  rose: { bg: "#FCE3E9", strong: "#DF7592", ink: "#7A253E" },
  sage: { bg: "#E7EEDF", strong: "#86A271", ink: "#3B4F2D" },
  lilac: { bg: "#F3E5F7", strong: "#B679C9", ink: "#5B2B6D" },
  apricot: { bg: "#FDEAD5", strong: "#E99F55", ink: "#764311" },
  mist: { bg: "#E7EBF0", strong: "#8897AB", ink: "#374252" },
};

const DARK: Record<ColorKey, Swatch> = {
  mint: { bg: "#1E3A2F", strong: "#7AD6AF", ink: "#CDF2E1" },
  peach: { bg: "#41291E", strong: "#F2A887", ink: "#FBDACB" },
  lavender: { bg: "#2E2848", strong: "#B2A2F5", ink: "#E2DBFD" },
  sky: { bg: "#1E2F47", strong: "#89BCF2", ink: "#D4E7FB" },
  butter: { bg: "#3A331E", strong: "#EACA68", ink: "#F6EAC2" },
  rose: { bg: "#42232C", strong: "#F29AB1", ink: "#FBD8E1" },
  sage: { bg: "#293224", strong: "#A8C394", ink: "#DCE7D3" },
  lilac: { bg: "#38273E", strong: "#D19EE1", ink: "#F0DBF6" },
  apricot: { bg: "#3F2F1D", strong: "#F3BA7F", ink: "#FBE2C8" },
  mist: { bg: "#292E36", strong: "#A8B4C4", ink: "#DDE2E9" },
};

export function isColorKey(key: unknown): key is ColorKey {
  return typeof key === "string" && (COLOR_KEYS as readonly string[]).includes(key);
}

/** A color you picked yourself, as #rrggbb. */
export type CustomColor = `#${string}`;
/** A screen's or terminal's color: one of the palette's, or a custom one. */
export type TintColor = ColorKey | CustomColor;

export function isCustomColor(v: unknown): v is CustomColor {
  return typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v);
}

export function isTintColor(v: unknown): v is TintColor {
  return isColorKey(v) || isCustomColor(v);
}

export function swatch(key: string | null | undefined, dark: boolean): Swatch | null {
  if (isColorKey(key)) return (dark ? DARK : LIGHT)[key];
  if (isCustomColor(key)) return customSwatch(key, dark);
  return null;
}

// ---- custom colors -----------------------------------------------------------------------
// The picked color is the strong one (dots, borders); the soft background and
// the text color come from its hue, at the lightness and the share of its
// chroma the hand-made palette uses (measured in OKLCH), per theme.

const SHADES = {
  light: { bg: { l: 0.945, c: 0.24, max: 0.04 }, ink: { l: 0.41, c: 0.75, max: 0.14 } },
  dark: { bg: { l: 0.305, c: 0.42, max: 0.06 }, ink: { l: 0.92, c: 0.4, max: 0.055 } },
};

const derived = new Map<string, Swatch>();

function customSwatch(hex: CustomColor, dark: boolean): Swatch {
  const key = `${hex}${dark ? "d" : "l"}`;
  let s = derived.get(key);
  if (!s) {
    const [, c, h] = hexToOklch(hex);
    const t = dark ? SHADES.dark : SHADES.light;
    const shade = (p: { l: number; c: number; max: number }) => oklchToHex(p.l, Math.min(c * p.c, p.max), h);
    s = { bg: shade(t.bg), strong: hex.toUpperCase(), ink: shade(t.ink) };
    derived.set(key, s);
  }
  return s;
}

const toLinear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const fromLinear = (c: number) => (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);

/** [lightness, chroma, hue in radians] */
export function hexToOklch(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  const r = toLinear((n >> 16) / 255);
  const g = toLinear(((n >> 8) & 255) / 255);
  const b = toLinear((n & 255) / 255);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return [L, Math.hypot(A, B), Math.atan2(B, A)];
}

/** The nearest sRGB color: chroma drops until it fits. */
export function oklchToHex(L: number, C: number, h: number): string {
  for (let c = C; ; c = Math.max(0, c - 0.004)) {
    const A = c * Math.cos(h);
    const B = c * Math.sin(h);
    const l = (L + 0.3963377774 * A + 0.2158037573 * B) ** 3;
    const m = (L - 0.1055613458 * A - 0.0638541728 * B) ** 3;
    const s = (L - 0.0894841775 * A - 1.291485548 * B) ** 3;
    const rgb = [
      4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
      -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
      -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ];
    if (c === 0 || rgb.every((v) => v >= -0.0005 && v <= 1.0005)) {
      return `#${rgb
        .map((v) => Math.round(Math.min(1, Math.max(0, fromLinear(v))) * 255).toString(16).padStart(2, "0"))
        .join("")
        .toUpperCase()}`;
    }
  }
}

export const COLOR_NAMES: Record<ColorKey, string> = {
  mint: "Mint",
  peach: "Peach",
  lavender: "Lavender",
  sky: "Sky",
  butter: "Butter",
  rose: "Rose",
  sage: "Sage",
  lilac: "Lilac",
  apricot: "Apricot",
  mist: "Mist",
};

/** CSS custom properties for a color (or the neutral accent), consumed by `.tinted` elements. */
export function colorVars(key: string | null | undefined, dark: boolean): React.CSSProperties {
  const s = swatch(key, dark);
  if (!s) return {} as React.CSSProperties;
  return { "--c-bg": s.bg, "--c-strong": s.strong, "--c-ink": s.ink } as React.CSSProperties;
}
