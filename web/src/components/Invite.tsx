import { useState } from "react";
import { isIos, isStandalone } from "../push";
import type { Household } from "../types";

export function Invite({ household, petName }: { household: Household; petName: string }) {
  const [message, setMessage] = useState<string | null>(null);

  const share = async () => {
    setMessage(null);
    const url = `${location.origin}/#join=${encodeURIComponent(household.code)}`;
    try {
      if (navigator.share) {
        const text = `Come and look after ${petName} with us! Our code is ${household.code}`;
        return await navigator.share({ text, url });
      }
    } catch (e) {
      // Closing the share sheet is not a failure.
      if (e instanceof DOMException && e.name === "AbortError") return;
    }
    try {
      await navigator.clipboard.writeText(url);
      setMessage("Invite link copied.");
    } catch {
      setMessage("Couldn't share the link. Send them the code instead.");
    }
  };

  return (
    <div className="field">
      <label>Invite someone</label>
      <div className="ticket">
        <span>{household.name}</span>
        <strong className="code">{household.code}</strong>
      </div>
      <button type="button" className="btn wide" onClick={share}>
        Share invite link
      </button>
      {message && (
        <p className="muted small" role="status">
          {message}
        </p>
      )}
      <p className="muted small">With the link or the code, anyone can join and look after {petName} too.</p>
      {isIos() && !isStandalone() && (
        <p className="muted small">
          Putting Hammi on your Home Screen? It may ask for this code the first time you open it there.
        </p>
      )}
    </div>
  );
}
