import { useLayoutEffect, useRef, useState, type FormEvent } from "react";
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

  // Moving can't be undone, so a double tap on Continue, or holding Enter, must not answer the next question.
  // Only a press that began a moment after it appeared counts.
  const askedAt = useRef(0);
  const pressedAt = useRef<number | null>(null);
  useLayoutEffect(() => {
    askedAt.current = performance.now();
    pressedAt.current = null;
  }, [confirming]);
  // A screen reader can click without any press before it.
  const deliberate = () => (pressedAt.current ?? performance.now()) - askedAt.current >= READ_MS;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!confirming) return setConfirming(true);
    if (!deliberate()) return;
    setBusy(true);
    const refused = await onAccept(eggName);
    setBusy(false);
    setError(refused);
    if (refused) setConfirming(false);
  };

  const notYet = (
    <button
      type="button"
      className="btn secondary wide"
      autoFocus={confirming}
      onClick={() => {
        if (!confirming || deliberate()) onClose();
      }}
    >
      Not yet
    </button>
  );

  return (
    <Sheet labelledBy="egg-title" className="dialog" onClose={onClose}>
      <form
        onSubmit={submit}
        onPointerDownCapture={() => {
          pressedAt.current = performance.now();
        }}
        onKeyDownCapture={(e) => {
          if (!e.repeat) pressedAt.current = performance.now();
          else if (e.key === "Enter") e.preventDefault();
        }}
      >
        {confirming ? (
          <>
            <h2 id="egg-title">Move {petName} to the Meadow?</h2>
            <p>
              {petName} moves for everyone in your household, and {eggName}'s egg starts hatching right away. {petName} stays in
              the Meadow for good.
            </p>
          </>
        ) : (
          <>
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
                value={name}
                maxLength={16}
                autoComplete="off"
                onChange={(e) => setName(e.target.value)}
              />
            </div>
          </>
        )}
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        {confirming && notYet}
        <button key={String(confirming)} type="submit" className="btn wide" disabled={!eggName || busy}>
          {confirming ? `Yes, move ${petName}` : "Continue"}
        </button>
        {!confirming && notYet}
      </form>
    </Sheet>
  );
}
