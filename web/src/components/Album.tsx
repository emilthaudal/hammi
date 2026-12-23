import { useEffect, useRef, useState } from "react";
import { api, UnauthorizedError } from "../api";
import { Frame } from "../game/frame";
import { bodySize, drawHammi } from "../game/hammi";
import { FORMS, formOf, FURS, furOf } from "../game/looks";
import { paint, PALETTES } from "../game/paint";
import { adultBody, coat, type Body } from "../game/sprites";
import { DATES } from "../time";
import type { PetCard } from "../types";

type Props = { token: string; onClose: () => void; onUnauthorized: () => void };

/** `body` is how the first one looked. Nobody has met one yet when `pets` is empty. */
type Tile = { id: string; name: string; hint: string; body: Body; pets: PetCard[] };

const count = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;

function summary(forms: Tile[], furs: Tile[]): string {
  const met = (tiles: Tile[]) => tiles.filter((t) => t.pets.length > 0).length;
  const both = (f: number, c: number) => [f && count(f, "form"), c && count(c, "colour")].filter(Boolean).join(" and ");
  const found = both(met(forms), met(furs));
  const left = both(forms.length - met(forms), furs.length - met(furs));
  if (!left) return "You've met every form and every colour. What a family!";
  return `${found ? `You've met ${found}. ` : ""}${left} still to meet, one egg at a time and in no hurry.`;
}

/** Every form and colour the household has raised, worked out from its pets. */
export function Album({ token, onClose, onUnauthorized }: Props) {
  const [pets, setPets] = useState<PetCard[] | null>(null);
  const [error, setError] = useState(false);
  const panel = useRef<HTMLElement>(null);

  // The button in the diary that opened this is gone, so focus starts here.
  useEffect(() => panel.current?.focus({ preventScroll: true }), []);

  useEffect(() => {
    api
      .album(token)
      .then((res) => setPets(res.pets))
      .catch((e) => (e instanceof UnauthorizedError ? onUnauthorized() : setError(true)));
  }, [token, onUnauthorized]);

  const forms = FORMS.map((form) => {
    const raised = (pets ?? []).filter((p) => formOf(p) === form.id);
    return { ...form, pets: raised, body: raised[0] ? adultBody(raised[0]) : coat(form.id, null) };
  });
  const furs = FURS.map((fur) => {
    const raised = (pets ?? []).filter((p) => furOf(p) === fur.id);
    // A pet from before the colours counts as honey, but doesn't look golden.
    return { ...fur, pets: raised, body: coat("kid", raised.length && raised.every((p) => !p.fur) ? null : fur.id) };
  });

  return (
    <section className="card album" aria-label="Album" ref={panel} tabIndex={-1}>
      <header>
        <h2>Album</h2>
        <button type="button" className="link" onClick={onClose}>
          Close
        </button>
      </header>
      {error && <p className="muted">Couldn't open the album. Try again in a moment.</p>}
      {!pets && !error && <p className="muted">Opening…</p>}
      {pets && (
        <>
          <p className="muted small">{summary(forms, furs)}</p>
          <h3>Grown-up forms</h3>
          <Tiles tiles={forms} columns={2} />
          <h3>Fur colours</h3>
          <Tiles tiles={furs} columns={3} />
        </>
      )}
    </section>
  );
}

function Tiles({ tiles, columns }: { tiles: Tile[]; columns: 2 | 3 }) {
  const [openId, setOpenId] = useState<string | null>(null);
  const at = tiles.findIndex((t) => t.id === openId);
  const items = tiles.map((t) => (
    <li key={t.id}>
      {t.pets.length > 0 ? (
        <button
          type="button"
          className="tile"
          aria-expanded={t.id === openId}
          onClick={() => setOpenId(t.id === openId ? null : t.id)}
        >
          <Portrait body={t.body} columns={columns} />
          <strong>{t.name}</strong>
        </button>
      ) : (
        <div className="tile">
          <Portrait body={t.body} columns={columns} hidden />
          <strong className="muted">???</strong>
          <span className="muted">{t.hint}</span>
        </div>
      )}
    </li>
  ));
  // Who it was, right below the row of the tapped tile.
  if (at >= 0)
    items.splice(at - (at % columns) + columns, 0, (
      <li key="who" className="who">
        {tiles[at].pets.map((p) => (
          <p key={p.id}>
            <strong>{p.name}</strong>{" "}
            <span className="muted">
              {p.movedAt
                ? `raised ${DATES.formatRange(new Date(p.hatchedAt), new Date(p.movedAt))}, now in the Meadow`
                : `hatched ${DATES.format(new Date(p.hatchedAt))}, at home with you`}
            </span>
          </p>
        ))}
      </li>
    ));
  return <ul className={`tiles by-${columns}`}>{items}</ul>;
}

/** A pet on its own little LCD, or only its shape when it is `hidden`. */
function Portrait({ body, columns, hidden = false }: { body: Body; columns: 2 | 3; hidden?: boolean }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [w, h, cell] = columns === 2 ? [25, 25, 4] : [23, 18, 3];

  useEffect(() => {
    const EMPTY = 99;
    const f = new Frame(w, h);
    f.px.fill(EMPTY);
    const size = bodySize(body);
    drawHammi(f, body, Math.floor((w - size.w) / 2), h - 2 - size.h, { frame: 0, expr: "normal" });
    f.px.forEach((v, i) => {
      f.px[i] = v === EMPTY ? 0 : hidden ? 1 : v;
    });
    const canvas = ref.current!;
    const scale = Math.round(cell * (window.devicePixelRatio || 1));
    canvas.width = w * scale;
    canvas.height = h * scale;
    paint(canvas.getContext("2d")!, f, scale, scale >= 5 ? Math.max(1, Math.round(scale / 9)) : 0, PALETTES.light);
  }, [body, hidden, w, h, cell]);

  return <canvas ref={ref} style={{ width: w * cell, height: h * cell }} aria-hidden="true" />;
}
