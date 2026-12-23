import { useEffect, useRef } from "react";
import { Frame } from "../game/frame";
import { reducedMotion } from "../game/hammi";
import { MEADOW_H, type MeadowScene } from "../game/meadow";
import { paint, PALETTES } from "../game/paint";

type Props = { scene: MeadowScene; selected: number | null; onTap: (pet: number) => void };

const TICK_MS = 80;

/** The Meadow's screen. It scrolls natively; the canvas stays put and draws the part of the world in view. */
export function MeadowLcd({ scene, selected, onTap }: Props) {
  const viewRef = useRef<HTMLDivElement>(null);
  const worldRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  /** CSS pixels per cell. */
  const cell = useRef(5);

  useEffect(() => {
    const view = viewRef.current!;
    const canvas = canvasRef.current!;
    const ctx = canvas.getContext("2d")!;
    let frame = new Frame(1, MEADOW_H);
    let scale = 1;
    let raf = 0;
    let last = 0;
    let scrolled = -1;

    const resize = () => {
      const dpr = window.devicePixelRatio || 1;
      scale = Math.max(1, Math.round(5 * dpr));
      cell.current = scale / dpr;
      scene.layout(Math.ceil(view.clientWidth / cell.current));
      // One more column than fits, for when the scroll position is between two cells.
      frame = new Frame(Math.ceil(view.clientWidth / cell.current) + 1, MEADOW_H);
      canvas.width = frame.w * scale;
      canvas.height = MEADOW_H * scale;
      canvas.style.width = `${canvas.width / dpr}px`;
      canvas.style.height = `${canvas.height / dpr}px`;
      worldRef.current!.style.width = `max(100%, ${scene.width * cell.current}px)`;
      last = 0;
    };
    const observer = new ResizeObserver(resize);
    observer.observe(view);
    resize();

    const loop = (t: number) => {
      raf = requestAnimationFrame(loop);
      // Not past the ends, where iOS bounces.
      const max = view.scrollWidth - view.clientWidth;
      const left = Math.min(max, Math.max(0, view.scrollLeft));
      if (left === scrolled && t - last < TICK_MS) return;
      last = t;
      scrolled = left;
      const cam = Math.floor(left / cell.current);
      canvas.style.transform = `translateX(${cam * cell.current - left}px)`;
      scene.render(frame, t, cam);
      const pal = scene.night ? PALETTES.dark : PALETTES.light;
      view.style.background = pal.bg;
      paint(ctx, frame, scale, Math.max(1, Math.round(scale / 9)), pal);
    };
    raf = requestAnimationFrame(loop);
    return () => {
      cancelAnimationFrame(raf);
      observer.disconnect();
    };
  }, [scene]);

  useEffect(() => {
    scene.selected = selected;
    if (selected === null) return;
    // To the top, where the card leaves the scene in view.
    window.scrollTo(0, 0);
    const view = viewRef.current!;
    const left = scene.centreOf(selected) * cell.current - view.clientWidth / 2;
    view.scrollTo({ left, behavior: reducedMotion() ? "auto" : "smooth" });
  }, [scene, selected]);

  return (
    <div
      className="lcd meadow-lcd"
      ref={viewRef}
      onClick={(e) => {
        const rect = worldRef.current!.getBoundingClientRect();
        const pet = scene.hit((e.clientX - rect.left) / cell.current, (e.clientY - rect.top) / cell.current);
        if (pet !== null) onTap(pet);
      }}
    >
      <div className="meadow-world" ref={worldRef}>
        <canvas ref={canvasRef} role="img" aria-label="The Meadow" />
      </div>
    </div>
  );
}
