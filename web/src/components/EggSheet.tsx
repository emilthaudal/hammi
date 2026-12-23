import { useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { NEST_EGG_ROWS } from "../game/sprites";
import { PixelArt } from "./Icons";
import { Sheet } from "./Sheet";

const READ_MS = 600;

type Props = {
  petName: string;
  /** Moves the pet to the Meadow and starts an egg with this name. Returns what went wrong, if anything. */
  onAccept: (name: string) => Promise<string | null>;
  onClose: () => void;
};

/** Explains the new egg, asks for a name, and then once more before the pet moves. */
export function EggSheet({ petName, onAccept, onClose }: Props) {
  const [name, setName] = useState("");
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const eggName = name.trim();

  // Moving can't be undone, so tapping on after Continue, or holding Enter, must not answer the next question.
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
    const refused = await onAccept(eggName);
    setBusy(false);
    setError(refused);
    if (refused) setConfirming(false);
  };

  // Both steps are always there, in the same rows, so the sheet keeps its size and place.
  return (
    <Sheet labelledBy={confirming ? "egg-confirm-title" : "egg-title"} className="dialog" onClose={onClose}>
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
              {petName} is all grown up. If you'd like to raise this egg, {petName} moves to the Meadow: happy there forever,
              never hungry or tired, and you can visit any time. The diary and your treasure box are kept.
            </p>
            <p>There's no hurry. The egg waits as long as you like, and nothing changes for {petName} until then.</p>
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
        <div className="egg-step" inert={!confirming}>
          <div>
            <PixelArt rows={NEST_EGG_ROWS} />
            <h2 id="egg-confirm-title">Move {petName} to the Meadow?</h2>
            <p>
              {petName} moves for everyone in your household, and {eggName}'s egg starts hatching right away. {petName} stays in
              the Meadow for good.
            </p>
          </div>
          <button ref={notYetRef} type="button" className="btn secondary wide" onClick={() => deliberate() && onClose()}>
            Not yet
          </button>
          <button type="button" className="btn wide" disabled={busy} onClick={accept}>
            Yes, move {petName}
          </button>
        </div>
      </form>
    </Sheet>
  );
}
