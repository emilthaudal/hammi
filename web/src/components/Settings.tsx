import { useEffect, useState } from "react";
import { api, refusal, UnauthorizedError } from "../api";
import { disablePush, enablePush, isIos, pushStatus, type PushStatus } from "../push";
import type { Session } from "../storage";
import type { Friends, Household, PetView } from "../types";
import { FriendsField } from "./Friends";
import { HowToPlay } from "./HowToPlay";
import { Invite } from "./Invite";
import { NameField } from "./NameField";
import { Sheet } from "./Sheet";

type Props = {
  session: Session;
  pet: PetView | null;
  friends: Friends | null;
  onFriends: (friends: Friends) => void;
  onRenamed: (pet: PetView) => void;
  /** The sitter came, because someone asked her to. */
  onSitter: (pet: PetView) => void;
  onLogout: () => void;
  onClose: () => void;
};

export function Settings({ session, pet, friends, onFriends, onRenamed, onSitter, onLogout, onClose }: Props) {
  const petName = pet?.name ?? "Hammi";
  const [household, setHousehold] = useState<Household | null>(null);
  const [householdError, setHouseholdError] = useState(false);
  const [push, setPush] = useState<PushStatus | "loading">("loading");
  const [pushError, setPushError] = useState<string | null>(null);
  const [sitterError, setSitterError] = useState<string | null>(null);

  useEffect(() => {
    pushStatus(session.token)
      .then(setPush)
      .catch(() => {
        setPush("off");
        setPushError("Couldn't check notifications for this household. Turn them on to try again.");
      });
  }, [session.token]);

  useEffect(() => {
    api
      .household(session.token)
      .then(setHousehold)
      .catch((e) => {
        if (e instanceof UnauthorizedError) onLogout();
        else setHouseholdError(true);
      });
  }, [session.token, onLogout]);

  const togglePush = async () => {
    setPushError(null);
    try {
      setPush(push === "on" ? await disablePush(session.token) : await enablePush(session.token));
    } catch (err) {
      if (err instanceof UnauthorizedError) return onLogout();
      setPushError(err instanceof Error ? err.message : "Couldn't change notifications.");
    }
  };

  const callSitter = async () => {
    setSitterError(null);
    try {
      onSitter(await api.callSitter(session.token));
    } catch (err) {
      if (err instanceof UnauthorizedError) return onLogout();
      setSitterError(refusal(err) ?? "Couldn't reach Granny Hazel. Try again in a moment.");
    }
  };

  return (
    <Sheet labelledBy="settings-title" className="settings" onClose={onClose}>
        <header>
          <h2 id="settings-title">Settings</h2>
          <button type="button" className="link" onClick={onClose}>
            Done
          </button>
        </header>

        {pet && (
          <NameField
            key={pet.id}
            label="Hamster's name"
            value={pet.name}
            maxLength={16}
            onSave={async (name) => onRenamed(await api.rename(session.token, pet.id, name))}
            onLogout={onLogout}
          />
        )}

        {pet && pet.stage !== "egg" && (
          <div className="field">
            <label>Take a break</label>
            {pet.sitter ? (
              <p className="muted small">
                {pet.sitter} is looking after {petName}. Tap <strong>I'm back</strong> below the screen when you are.
              </p>
            ) : (
              <>
                <button type="button" className="btn" onClick={callSitter}>
                  Ask Granny Hazel to come
                </button>
                <p className="muted small">
                  She looks after {petName} until one of you is back. Nobody gets notifications meanwhile.
                </p>
              </>
            )}
            {sitterError && <p className="muted small">{sitterError}</p>}
          </div>
        )}

        {household && (
          <>
            <NameField
              label="Household's name"
              value={household.name}
              maxLength={32}
              onSave={async (name) => setHousehold(await api.renameHousehold(session.token, name))}
              onLogout={onLogout}
            />
            <Invite household={household} petName={petName} />
          </>
        )}
        {householdError && <p className="muted small">Couldn't load your household. Open Settings again to retry.</p>}

        {friends && (
          <FriendsField session={session} petName={petName} friends={friends} onChange={onFriends} onLogout={onLogout} />
        )}

        {push !== "unconfigured" && (
          <div className="field">
            <label>Notifications</label>
            {push === "loading" && <p className="muted small">Checking…</p>}
            {push === "needs-install" && (
              <p className="muted small">
                To get notifications on {isIos() ? "iPhone" : "this device"}, tap <strong>Share</strong> then{" "}
                <strong>Add to Home Screen</strong>, and open Hammi from there.
              </p>
            )}
            {push === "unsupported" && <p className="muted small">This browser can't show notifications.</p>}
            {push === "denied" && (
              <p className="muted small">Notifications are blocked. Allow them for Hammi in your device settings.</p>
            )}
            {(push === "on" || push === "off") && (
              <button type="button" className="btn" onClick={togglePush}>
                {push === "on" ? "Turn off notifications" : "Turn on notifications"}
              </button>
            )}
            {push === "on" && <p className="muted small">{petName} will send a gentle nudge now and then.</p>}
            {pushError && <p className="muted small">{pushError}</p>}
          </div>
        )}

        <HowToPlay petName={petName} />

        <div className="field">
          <label>Signed in as {session.name}</label>
          <button type="button" className="btn secondary" onClick={onLogout}>
            Log out
          </button>
        </div>
    </Sheet>
  );
}
