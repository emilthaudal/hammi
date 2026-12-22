import { useEffect, useState, type FormEvent } from "react";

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

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!confirming) return setConfirming(true);
    setBusy(true);
    setError(await onAccept(eggName));
    setBusy(false);
  };

  const notYet = (
    <button type="button" className="btn secondary wide" onClick={onClose}>
      Not yet
    </button>
  );

  return (
    <div className="overlay" role="dialog" aria-modal="true" aria-labelledby="egg-title" onClick={onClose}>
      <form className="card dialog" onClick={(e) => e.stopPropagation()} onSubmit={submit}>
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
        {/* In this order, a double tap on Continue lands on "Not yet". */}
        {confirming && notYet}
        <button key={String(confirming)} type="submit" className="btn wide" disabled={!eggName || busy}>
          {confirming ? `Yes, move ${petName}` : "Continue"}
        </button>
        {!confirming && notYet}
      </form>
    </div>
  );
}
