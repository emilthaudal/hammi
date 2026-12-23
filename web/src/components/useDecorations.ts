import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api";
import type { MeadowScene } from "../game/meadow";
import type { Decoration, TreasureId } from "../types";

type Spot = [x: number, y: number];

/**
 * The treasures in the Meadow. Changes show at once and are saved one after the other. When all are, the list is what the
 * server says, so a change that couldn't be saved goes back and those of the others appear.
 */
export function useDecorations(token: string, scene: MeadowScene, onSaved: (error: unknown) => void) {
  const [decorations, setDecorations] = useState<Decoration[]>([]);
  const saved = useRef<Decoration[]>([]);
  const queue = useRef(Promise.resolve());
  const waiting = useRef(0);
  /** One is being moved, so the server's list has to wait. */
  const moving = useRef(false);

  useEffect(() => scene.decorate(decorations), [scene, decorations]);

  const load = useCallback((list: Decoration[]) => {
    saved.current = list;
    setDecorations(list);
  }, []);

  const show = (item: TreasureId, at: Spot | null) =>
    setDecorations((all) => {
      const next = at && { item, x: at[0], y: at[1] };
      if (!next) return all.filter((d) => d.item !== item);
      return all.some((d) => d.item === item) ? all.map((d) => (d.item === item ? next : d)) : [...all, next];
    });

  const move = (item: TreasureId, at: Spot) => {
    moving.current = true;
    show(item, at);
  };

  /** Puts a treasure at a spot, or takes it back when there is none. */
  const save = (item: TreasureId, at: Spot | null) => {
    moving.current = false;
    show(item, at);
    waiting.current++;
    queue.current = queue.current.then(async () => {
      try {
        saved.current = (await api.decorate(token, item, at)).decorations;
        onSaved(null);
      } catch (e) {
        onSaved(e);
      }
      if (--waiting.current === 0 && !moving.current) setDecorations(saved.current);
    });
  };

  return { decorations, load, move, save };
}
