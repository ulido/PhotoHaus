import { useEffect, useRef, useState } from "react";
import type { PicasaTextOverlay } from "../../types";

interface PicasaTextOverlayLayerProps {
  overlays?: PicasaTextOverlay[];
}

function resolveFontStack(family: string): string {
  const clean = family.replace(/['"]/g, "").trim();
  const lower = clean.toLowerCase();
  if (!clean) return "system-ui, -apple-system, sans-serif";
  if (lower.includes("times") || lower.includes("georgia") || lower.includes("garamond")) {
    return `"${clean}", Georgia, "Times New Roman", serif`;
  }
  if (lower.includes("comic") || lower.includes("brush") || lower.includes("script") || lower.includes("lucida handwriting")) {
    return `"${clean}", "Comic Sans MS", "Bradley Hand", cursive`;
  }
  if (lower.includes("courier") || lower.includes("consolas")) {
    return `"${clean}", "Courier New", monospace`;
  }
  return `"${clean}", "Helvetica Neue", Arial, system-ui, sans-serif`;
}

/**
 * Non-destructively renders Picasa 3 `.picasa.ini` text overlays directly over
 * a photo or collage without ever modifying the original NAS file.
 */
export function PicasaTextOverlayLayer({
  overlays,
}: PicasaTextOverlayLayerProps) {
  const boxRef = useRef<HTMLDivElement>(null);
  const [boxHeight, setBoxHeight] = useState(0);

  useEffect(() => {
    const el = boxRef.current;
    if (!el || !overlays || overlays.length === 0) return;
    const measure = () => {
      const h = el.getBoundingClientRect().height;
      if (h > 0) setBoxHeight(h);
    };
    measure();
    const obs = new ResizeObserver(measure);
    obs.observe(el);
    return () => obs.disconnect();
  }, [overlays]);

  if (!overlays || overlays.length === 0) return null;

  return (
    <div
      ref={boxRef}
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 overflow-hidden select-none"
    >
      {boxHeight > 0 &&
        overlays.map((ov, idx) => {
          const fontSizePx = Math.max(7, ov.size * boxHeight * 1.15);
          const angleDeg = (ov.angleRad * 180) / Math.PI;
          const strokeWidth = Math.max(0.6, fontSizePx * 0.045);
          const textShadow = ov.outlineColor
            ? `0 0 ${strokeWidth * 1.6}px ${ov.outlineColor}, ${strokeWidth * 0.6}px ${strokeWidth * 0.6}px ${strokeWidth}px ${ov.outlineColor}, -${strokeWidth * 0.6}px -${strokeWidth * 0.6}px ${strokeWidth}px ${ov.outlineColor}`
            : undefined;

          return (
            <div
              key={`${idx}-${ov.text.slice(0, 12)}`}
              style={{
                position: "absolute",
                left: `${ov.x * 100}%`,
                top: `${ov.y * 100}%`,
                transform: `translate(-50%, -50%) rotate(${angleDeg}deg)`,
                fontFamily: resolveFontStack(ov.fontFamily),
                fontSize: `${fontSizePx}px`,
                fontWeight: ov.bold ? 700 : 500,
                fontStyle: ov.italic ? "italic" : "normal",
                color: ov.fillColor,
                textShadow,
                lineHeight: 1.18,
                whiteSpace: "pre-wrap",
                textAlign: "center",
                maxWidth: "92%",
              }}
            >
              {ov.text}
            </div>
          );
        })}
    </div>
  );
}
