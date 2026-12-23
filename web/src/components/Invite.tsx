import { useState, type ReactNode } from "react";
import { isIos, isStandalone } from "../push";
import type { Household } from "../types";

type ShareProps = { className: string; children: ReactNode; text: string; hash: string; copied: string; failed: string };

/** Opens the share sheet with a link to the app, or copies it where there is none. */
export function ShareLink({ className, children, text, hash, copied, failed }: ShareProps) {
  const [message, setMessage] = useState<string | null>(null);

  const share = async () => {
    setMessage(null);
    const url = `${location.origin}/#${hash}`;
    try {
      if (navigator.share) return await navigator.share({ text, url });
    } catch (e) {
      // Closing the share sheet is not a failure.
      if (e instanceof DOMException && e.name === "AbortError") return;
    }
    try {
      await navigator.clipboard.writeText(url);
      setMessage(copied);
    } catch {
      setMessage(failed);
    }
  };

  return (
    <>
      <button type="button" className={className} onClick={share}>
        {children}
      </button>
      {message && (
        <p className="muted small" role="status">
          {message}
        </p>
      )}
    </>
  );
}

/** The two links a household can share: to look after this pet together, or to start a household with another one. */
export function Invite({ household, petName }: { household: Household; petName: string }) {
  return (
    <>
      <div className="field">
        <label>Invite someone to look after {petName}</label>
        <div className="ticket">
          <span>{household.name}</span>
          <strong className="code">{household.code}</strong>
        </div>
        <ShareLink
          className="btn wide"
          text={`Come and look after ${petName} with us! Our code is ${household.code}`}
          hash={`join=${encodeURIComponent(household.code)}`}
          copied="Invite link copied."
          failed="Couldn't share the link. Send them the code instead."
        >
          Share invite link
        </ShareLink>
        <p className="muted small">With the link or the code, anyone can join and look after {petName} too.</p>
        {isIos() && !isStandalone() && (
          <p className="muted small">
            Putting Hammi on your Home Screen? It may ask for this code the first time you open it there.
          </p>
        )}
      </div>
      <div className="field">
        <label>Give someone their own hamster</label>
        <p className="muted small">
          They get a new egg in a household of their own. They can't see {petName} or your household with this link.
        </p>
        <ShareLink
          className="btn secondary wide"
          text="Here's an egg for you! Open the link to start your own household and hatch a hamster."
          hash={`start=${household.startKey}`}
          copied="Link to a new egg copied."
          failed="Couldn't share the link. Try again in a moment."
        >
          Share a new egg
        </ShareLink>
      </div>
    </>
  );
}
