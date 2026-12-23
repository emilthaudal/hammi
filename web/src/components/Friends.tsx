import { useEffect, useState, type ReactNode } from "react";
import { api, ApiError, friendError, UnauthorizedError } from "../api";
import type { Session } from "../storage";
import type { Friend, FriendLink, Friends } from "../types";
import { ShareLink } from "./Invite";
import { Sheet } from "./Sheet";

/** What friends get to see, in every place that asks. */
const WHAT_FRIENDS_SEE = "All you see of each other is the pet's name and looks, and what the household is called.";

type AskProps = {
  title: ReactNode;
  /** Saying yes only asks the other household. */
  asksThem?: boolean;
  /** Saves the answer. The sheet closes by itself, unless this throws. */
  onAnswer: (yes: boolean) => Promise<void>;
  onLogout: () => void;
  onClose: () => void;
};

/** Asks about being friends. Closing it any other way than with a button answers nothing. */
export function AskSheet({ title, asksThem, onAnswer, onLogout, onClose }: AskProps) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const answer = async (yes: boolean) => {
    setBusy(true);
    setError(null);
    try {
      await onAnswer(yes);
    } catch (e) {
      if (e instanceof UnauthorizedError) return onLogout();
      setError(friendError(e));
      setBusy(false);
    }
  };

  return (
    <Sheet labelledBy="ask-title" className="dialog" onClose={onClose}>
      <h2 id="ask-title">{title}</h2>
      <p>
        {asksThem ? "If they'd like that too, your pets visit" : "Then your pets visit"} each other now and then. {WHAT_FRIENDS_SEE}
      </p>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <button type="button" className="btn wide" disabled={busy} onClick={() => answer(true)}>
        {asksThem ? "Yes, ask them" : "Yes, be friends"}
      </button>
      <button type="button" className="btn secondary wide" disabled={busy} onClick={() => answer(false)}>
        No thanks
      </button>
    </Sheet>
  );
}

type LinkProps = {
  session: Session;
  friendKey: string;
  /** The link has been dealt with. */
  onClose: () => void;
  /** It couldn't be checked, and waits until the app opens again. */
  onLater: () => void;
  onLogout: () => void;
};

/** Someone who is logged in opened a friend link. */
export function FriendLinkSheet({ session, friendKey, onClose, onLater, onLogout }: LinkProps) {
  const [link, setLink] = useState<FriendLink | null>(null);
  /** `dead` when the link itself is no good, so trying again is no use. */
  const [error, setError] = useState<{ text: string; dead: boolean; tries: number } | null>(null);
  const [tries, setTries] = useState(1);

  useEffect(() => {
    let gone = false;
    api
      .checkFriend(session.token, friendKey)
      .then((link) => !gone && setLink(link))
      .catch((e) => {
        if (gone) return;
        if (e instanceof UnauthorizedError) onLogout();
        else setError({ text: friendError(e), dead: e instanceof ApiError && (e.status === 404 || e.status === 400), tries });
      });
    return () => {
      gone = true;
    };
  }, [session.token, friendKey, onLogout, tries]);

  if (!link && !error) return null;
  if (link?.is === "new")
    return (
      <AskSheet
        title={
          <>
            Be friends with <bdi>{link.name}</bdi>?
          </>
        }
        onAnswer={async (yes) => {
          if (!yes) return onClose();
          await api.befriend(session.token, friendKey);
          setLink({ ...link, is: "friends" });
        }}
        onLogout={onLogout}
        onClose={onClose}
      />
    );
  if (!link && error && !error.dead)
    return (
      <Sheet labelledBy="friend-title" className="dialog" onClose={onLater}>
        <h2 id="friend-title">Couldn't check the friend link</h2>
        <p role="status">{error.text} The link waits here until then.</p>
        <button type="button" className="btn wide" disabled={error.tries < tries} onClick={() => setTries(tries + 1)}>
          Try again
        </button>
        <button type="button" className="btn secondary wide" onClick={onLater}>
          Later
        </button>
      </Sheet>
    );
  return (
    <Sheet key="answer" labelledBy="friend-title" className="dialog" onClose={onClose}>
      <h2 id="friend-title">
        {!link ? (
          "This link didn't open"
        ) : link.is === "own" ? (
          "This is your own friend link"
        ) : (
          <>
            You're friends with <bdi>{link.name}</bdi>
          </>
        )}
      </h2>
      <p>
        {!link
          ? error?.text
          : link.is === "own"
            ? "Send it to someone with a household of their own, and your pets can visit each other."
            : "Your pets will visit each other now and then."}
      </p>
      <button type="button" className="btn wide" onClick={onClose}>
        OK
      </button>
    </Sheet>
  );
}

type FriendsProps = {
  session: Session;
  petName: string;
  friends: Friends;
  onChange: (friends: Friends) => void;
  onLogout: () => void;
};

/** The part of Settings about friends. */
export function FriendsField({ session, petName, friends, onChange, onLogout }: FriendsProps) {
  const [ending, setEnding] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const change = async (sent: Promise<Friends>) => {
    setError(null);
    try {
      onChange(await sent);
      setEnding(null);
    } catch (e) {
      if (e instanceof UnauthorizedError) onLogout();
      else setError(friendError(e));
    }
  };
  const answer = (f: Friend, yes: boolean) => change(api.answerFriend(session.token, f.id, yes));

  return (
    <div className="field">
      <label>Friends</label>
      <p className="muted small">
        Friends' pets drop by for an hour or two now and then, and {petName} visits them. {WHAT_FRIENDS_SEE}
      </p>
      {(friends.requests.length > 0 || friends.friends.length > 0) && (
        <ul className="friends">
          {friends.requests.map((f) => (
            <li key={f.id}>
              <span>
                <bdi>{f.name}</bdi> would like to be friends
              </span>
              <button type="button" className="chip" onClick={() => answer(f, true)}>
                Yes
              </button>
              <button type="button" className="chip" onClick={() => answer(f, false)}>
                No thanks
              </button>
            </li>
          ))}
          {friends.friends.map((f) =>
            ending === f.id ? (
              <li key={f.id}>
                <span>
                  Stop being friends with <bdi>{f.name}</bdi>? They won't get a message. Friend links you shared before stop working.
                </span>
                <button type="button" className="chip" onClick={() => change(api.endFriendship(session.token, f.id))}>
                  Stop
                </button>
                <button type="button" className="chip" autoFocus onClick={() => setEnding(null)}>
                  Stay friends
                </button>
              </li>
            ) : (
              <li key={f.id}>
                <span>
                  <bdi>{f.name}</bdi>
                </span>
                <button type="button" className="chip" aria-label={`End the friendship with ${f.name}`} onClick={() => setEnding(f.id)}>
                  End
                </button>
              </li>
            ),
          )}
        </ul>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <ShareLink
        className="btn secondary wide"
        text={`Shall we be friends? Then ${petName} can come and visit your hamster.`}
        hash={`friend=${friends.key}`}
        copied="Friend link copied."
        failed="Couldn't share the link. Try again in a moment."
      >
        Share a friend link
      </ShareLink>
    </div>
  );
}
