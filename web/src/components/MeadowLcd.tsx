import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { Frame } from "../game/frame";
import { reducedMotion } from "../game/hammi";
import { MEADOW_H, type MeadowScene } from "../game/meadow";
import { paint, PALETTES } from "../game/paint";
import { treasureName } from "../game/treasures";
import type { Decoration } from "../types";

type Props = {
  scene: MeadowScene;
  selected: number | null;
  /** Called with a cell of the world. */
  onTap: (x: number, y: number) => void;
  /** Laid over the world, with the size of a cell in CSS pixels. */
  children?: (cell: number) => ReactNode;
};

const TICK_MS = 80;

/** The Meadow's screen. It scrolls natively; the canvas stays put and draws the part of the world in view. */
export function MeadowLcd({ scene, selected, onTap, children }: Props) {
  const viewRef = useRef<HTMLDivElement>(null);
  const worldRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  /** CSS pixels per cell. */
  const cell = useRef(5);
  /** The width of the world, to lay the children out again when it changes. */
  const [, setWidth] = useState(0);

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
      setWidth(scene.width * cell.current);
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
        onTap((e.clientX - rect.left) / cell.current, (e.clientY - rect.top) / cell.current);
      }}
    >
      <div className="meadow-world" ref={worldRef}>
        <canvas ref={canvasRef} role="img" aria-label="The Meadow" />
        {children?.(cell.current)}
      </div>
    </div>
  );
}

type HandleProps = {
  scene: MeadowScene;
  decoration: Decoration;
  cell: number;
  held: boolean;
  onHold: () => void;
  onMove: (at: [number, number]) => void;
  onDrop: (at: [number, number]) => void;
  onTakeBack: () => void;
};

const STEPS: Record<string, [number, number]> = { ArrowLeft: [-2, 0], ArrowRight: [2, 0], ArrowUp: [0, -2], ArrowDown: [0, 2] };

/** Invisible, over a treasure in the Meadow, to drag it with a finger or move it with the arrow keys. */
export function DecorationHandle({ scene, decoration, cell, held, onHold, onMove, onDrop, onTakeBack }: HandleProps) {
  const { item, x, y } = decoration;
  const [cx, cy] = scene.middleOf(x, y);
  /** Where the finger went down, relative to the middle, in cells. */
  const grip = useRef<[number, number] | null>(null);
  /** Where it was moved to, until that is saved. */
  const moved = useRef<[number, number] | null>(null);

  const move = (cellX: number, cellY: number) => {
    const at = scene.spotAt(cellX, cellY);
    if (at[0] === x && at[1] === y) return;
    moved.current = at;
    onMove(at);
  };
  const drop = () => {
    grip.current = null;
    if (moved.current) onDrop(moved.current);
    moved.current = null;
  };
  const pointer = (e: PointerEvent): [number, number] => {
    const world = e.currentTarget.parentElement!.getBoundingClientRect();
    return [(e.clientX - world.left) / cell, (e.clientY - world.top) / cell];
  };
  const onKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === "Delete" || e.key === "Backspace") {
      moved.current = null;
      return onTakeBack();
    }
    const step = STEPS[e.key];
    if (!step) return;
    e.preventDefault();
    move(cx + step[0], cy + step[1]);
    e.currentTarget.scrollIntoView({ block: "nearest", inline: "nearest" });
  };

  return (
    <button
      type="button"
      id={`placed-${item}`}
      className={held ? "decoration held" : "decoration"}
      style={{ transform: `translate(${cx * cell}px, ${cy * cell}px) translate(-50%, -50%)`, zIndex: held ? 1001 : y }}
      aria-label={`Move the ${treasureName(item)}`}
      aria-describedby="decorate-help"
      onFocus={onHold}
      onClick={(e) => {
        e.stopPropagation();
        onHold();
      }}
      onPointerDown={(e) => {
        if (grip.current) return;
        // So the arrow keys work after a drag. WebKit doesn't focus a button by itself.
        e.currentTarget.focus({ preventScroll: true });
        e.currentTarget.setPointerCapture(e.pointerId);
        const [px, py] = pointer(e);
        grip.current = [px - cx, py - cy];
        onHold();
      }}
      // Or WebKit takes the focus away again.
      onMouseDown={(e) => e.preventDefault()}
      onPointerMove={(e) => {
        if (!grip.current || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
        const [px, py] = pointer(e);
        move(px - grip.current[0], py - grip.current[1]);
      }}
      onLostPointerCapture={drop}
      onKeyDown={onKeyDown}
      onKeyUp={drop}
      onBlur={() => !grip.current && drop()}
    />
  );
}
