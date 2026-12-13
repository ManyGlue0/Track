/** Track's own color picker: a saturation/brightness square, a hue bar and a
 *  hex field. Every change applies at once (`onChange`, as #rrggbb). */

import { useEffect, useRef, useState } from "react";

interface Hsv {
  h: number; // 0..360
  s: number; // 0..1
  v: number; // 0..1
}

const clamp = (n: number) => Math.min(1, Math.max(0, n));

function hexToHsv(hex: string): Hsv {
  const n = parseInt(hex.slice(1), 16);
  const r = (n >> 16) / 255;
  const g = ((n >> 8) & 255) / 255;
  const b = (n & 255) / 255;
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  let h = 0;
  if (d) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h = (h * 60 + 360) % 360;
  }
  return { h, s: max ? d / max : 0, v: max };
}

function hsvToHex({ h, s, v }: Hsv): string {
  const f = (k: number) => {
    const x = (k + h / 60) % 6;
    return v - v * s * Math.max(0, Math.min(x, 4 - x, 1));
  };
  return `#${[f(5), f(3), f(1)].map((c) => Math.round(c * 255).toString(16).padStart(2, "0")).join("").toUpperCase()}`;
}

/** Pointer down and drag over an area: where the pointer is, 0..1 on each axis. */
function dragArea(onPoint: (x: number, y: number) => void) {
  const at = (e: React.PointerEvent<HTMLDivElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    onPoint(clamp((e.clientX - r.left) / r.width), clamp((e.clientY - r.top) / r.height));
  };
  return {
    onPointerDown: (e: React.PointerEvent<HTMLDivElement>) => {
      if (e.button !== 0) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      at(e);
    },
    onPointerMove: (e: React.PointerEvent<HTMLDivElement>) => {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) at(e);
    },
  };
}

export function ColorPicker({ value, onChange, onDone }: { value: string; onChange: (hex: string) => void; onDone: () => void }) {
  // The hue is kept here: a gray or black has none, and dragging through one
  // shouldn't lose it.
  const [hsv, setHsv] = useState(() => hexToHsv(value));
  const [text, setText] = useState(value.slice(1).toUpperCase());
  const sent = useRef(value.toUpperCase());

  // A color set from elsewhere (a swatch) shows up here.
  useEffect(() => {
    if (value.toUpperCase() === sent.current) return;
    sent.current = value.toUpperCase();
    setHsv(hexToHsv(value));
    setText(value.slice(1).toUpperCase());
  }, [value]);

  const apply = (next: Hsv, typed?: string) => {
    setHsv(next);
    const hex = typed ?? hsvToHex(next);
    sent.current = hex;
    if (typed === undefined) setText(hex.slice(1));
    onChange(hex);
  };

  const sv = dragArea((x, y) => apply({ h: hsv.h, s: x, v: 1 - y }));
  const hue = dragArea((x) => apply({ ...hsv, h: Math.min(359.9, x * 360) }));
  const current = hsvToHex(hsv);

  return (
    <div className="color-picker">
      <div className="color-picker-sv" style={{ "--hue": hsv.h } as React.CSSProperties} {...sv}>
        <span className="color-picker-sv-thumb" style={{ left: `${hsv.s * 100}%`, top: `${(1 - hsv.v) * 100}%`, background: current }} />
      </div>
      <div className="color-picker-hue" {...hue}>
        <span className="color-picker-hue-thumb" style={{ left: `${(hsv.h / 360) * 100}%`, background: `hsl(${hsv.h} 100% 50%)` }} />
      </div>
      <label className="color-picker-hex">
        <span className="color-picker-hex-dot" style={{ background: current }} />
        <span className="color-picker-hex-hash">#</span>
        <input
          value={text}
          spellCheck={false}
          maxLength={7}
          aria-label="Hex color"
          onChange={(e) => {
            const t = e.target.value.replace(/[^0-9a-f]/gi, "").slice(0, 6).toUpperCase();
            setText(t);
            if (t.length === 6) apply(hexToHsv(`#${t}`), `#${t}`);
          }}
          onBlur={() => setText(current.slice(1))}
          onKeyDown={(e) => {
            // Enter closes the picker; it doesn't also confirm what's behind it.
            if (e.key === "Enter") {
              e.preventDefault();
              e.stopPropagation();
              onDone();
            }
          }}
        />
      </label>
    </div>
  );
}
