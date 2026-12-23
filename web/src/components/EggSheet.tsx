import { useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { NEST_EGG_ROWS } from "../game/sprites";
import { PixelArt } from "./Icons";
import { Sheet } from "./Sheet";

const READ_MS = 600;

type Props = {
  petName: string;
  /** The name of a former pet that lives at home now. */
  housemate?: string;
  /** Starts an egg with this name; the pet stays at home with it, or lives in the Meadow. Returns what went wrong, if anything. */
  onAccept: (name: string, stays: boolean) => Promise<string | null>;
  onClose: () => void;
};

/** Explains the new egg, asks for a name, and then who lives at home with it. */
export function EggSheet({ petName, housemate, onAccept, onClose }: Props) {
  const [name, setName] = useState("");
  const [stays, setStays] = useState(!housemate);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const eggName = name.trim();

  // An egg can't be put back, so tapping on after Continue, or holding Enter, must not answer the next question.
  // Only a press that began a moment after it appeared counts, and a press that came too soon starts the wait again.
  // The layout helps too: "Not yet" takes the place of Continue, and "Yes" is never where Continue was.
  const askedAt = useRef(0);
  const pressedAt = useRef<number | null>(null);
  const deliberate = () => {
    const now = performance.now();
    // A screen reader can click without any press before it.
    const ok = (pressedAt.current ?? now) - askedAt.current >= READ_MS;
    pressedAt.current = null;
    if (!ok) askedAt.current = now;
    return ok;
  };

  const nameRef = useRef<HTMLInputElement>(null);
  const notYetRef = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    askedAt.current = performance.now();
    pressedAt.current = null;
    // Without scrolling, so nothing moves under the finger.
    if (confirming) notYetRef.current?.focus({ preventScroll: true });
    else if (error) nameRef.current?.focus();
  }, [confirming]);

  const accept = async () => {
    if (!deliberate()) return;
    setBusy(true);
    const refused = await onAccept(eggName, stays);
    setBusy(false);
    setError(refused);
    if (refused) setConfirming(false);
  };

  const homes = housemate
    ? [
        { stays: false, title: housemate, text: `${petName} lives in the Meadow, and can come home whenever you like.` },
        { stays: true, title: petName, text: `${housemate} lives in the Meadow, and can come home whenever you like.` },
      ]
    : [
        { stays: true, title: "Stay here with the little one", text: `${petName} and ${eggName} share the home, and ${petName} needs no looking after.` },
        { stays: false, title: "Move to the Meadow", text: `${petName} plays in the grass, and can come home whenever you like.` },
      ];

  // Both steps are always there, in the same rows, so the sheet keeps its size and place.
  return (
    <Sheet labelledBy={confirming ? "egg-confirm-title" : "egg-title"} className="dialog" locked={busy} onClose={onClose}>
      <form
        className="egg-sheet"
        onSubmit={(e: FormEvent) => {
          e.preventDefault();
          setConfirming(true);
        }}
        onPointerDownCapture={() => {
          pressedAt.current = performance.now();
        }}
        onKeyDownCapture={(e) => {
          if (!e.repeat) pressedAt.current = performance.now();
          else if (e.key === "Enter") e.preventDefault();
        }}
      >
        <div className="egg-step" inert={confirming}>
          <div>
            <h2 id="egg-title">A new egg is waiting</h2>
            <p>
              {petName} is all grown up, and would make a lovely big sibling. If you'd like to raise this egg, {petName} can stay
              right here with you.
            </p>
            <p>There's no hurry. The egg waits as long as you like.</p>
            <div className="field">
              <label htmlFor="egg-name">Name for the new hamster</label>
              <input
                id="egg-name"
                ref={nameRef}
                value={name}
                maxLength={16}
                autoComplete="off"
                onChange={(e) => setName(e.target.value)}
              />
            </div>
            {error && (
              <p className="error" role="alert">
                {error}
              </p>
            )}
          </div>
          <button type="submit" className="btn wide" disabled={!eggName}>
            Continue
          </button>
          <button type="button" className="btn secondary wide" onClick={onClose}>
            Not yet
          </button>
        </div>
        <div className="egg-step" inert={!confirming || busy}>
          <div>
            <PixelArt rows={NEST_EGG_ROWS} />
            <h2 id="egg-confirm-title">
              {housemate ? `Who lives at home with ${eggName}?` : `Where should ${petName} live?`}
            </h2>
            <div role="radiogroup" aria-labelledby="egg-confirm-title" className="homes">
              {homes.map((home) => (
                <label key={home.title}>
                  <input type="radio" name="home" checked={stays === home.stays} onChange={() => setStays(home.stays)} />
                  <span>
                    <strong>{home.title}</strong>
                    <span className="muted">{home.text}</span>
                  </span>
                </label>
              ))}
            </div>
          </div>
          <button ref={notYetRef} type="button" className="btn secondary wide" onClick={() => deliberate() && onClose()}>
            Not yet
          </button>
          <button type="button" className="btn wide" disabled={busy} onClick={accept}>
            Start {eggName}'s egg
          </button>
        </div>
      </form>
    </Sheet>
  );
}
