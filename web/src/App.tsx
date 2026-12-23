import { useCallback, useEffect, useState } from "react";
import { FriendLinkSheet } from "./components/Friends";
import { GameScreen } from "./components/GameScreen";
import { Login } from "./components/Login";
import { Start } from "./components/Start";
import { SwitchHousehold } from "./components/SwitchHousehold";
import { movePush } from "./push";
import { clearSession, loadFriendKey, loadSession, saveFriendKey, saveSession, saveWelcome, type Session } from "./storage";

export type Link = { kind: "join" | "start"; secret: string };

/** An invite link, /#join=<code>, a start link, /#start=<key>, or a friend link, /#friend=<key>. Takes it out of the address bar. */
function takeLink(): Link | { kind: "friend"; secret: string } | null {
  const [, kind, secret] = location.hash.match(/^#(join|start|friend)=(.+)$/) ?? [];
  if (!secret) return null;
  history.replaceState(null, "", location.pathname + location.search);
  const link = { kind: kind as Link["kind"] | "friend", secret };
  try {
    return { ...link, secret: decodeURIComponent(secret) };
  } catch {
    return link;
  }
}

const opened = takeLink();
const openedWith = opened?.kind === "friend" ? null : opened;

export function App() {
  const [session, setSession] = useState<Session | null>(loadSession);
  const [link, setLink] = useState(openedWith);
  const [switching, setSwitching] = useState(false);
  /** From a friend link. It waits here, and on the device, while someone logs in or starts a household first. */
  const [friendKey, setFriendKey] = useState(() => (opened?.kind === "friend" ? opened.secret : loadFriendKey()));
  useEffect(() => saveFriendKey(friendKey), [friendKey]);
  /** It couldn't be checked, so it is left alone until the app opens again. */
  const [friendLater, setFriendLater] = useState(false);

  // A link opened while the app is already open.
  useEffect(() => {
    const onHashChange = () => {
      const link = takeLink();
      if (!link) return;
      if (link.kind === "friend") {
        setFriendLater(false);
        return setFriendKey(link.secret);
      }
      setLink(link);
      setSwitching(false);
    };
    window.addEventListener("hashchange", onHashChange);
    return () => window.removeEventListener("hashchange", onHashChange);
  }, []);

  const dropLink = useCallback(() => {
    setLink(null);
    setSwitching(false);
  }, []);

  const login = useCallback(
    (s: Session, started = false) => {
      saveSession(s);
      setSession(s);
      saveWelcome(started);
      dropLink();
    },
    [dropLink],
  );

  // After logging in, and again each time the app opens in case it failed. Settings shows it when it keeps failing.
  useEffect(() => {
    if (session) movePush(session.token).catch(() => undefined);
  }, [session]);

  const dropFriendKey = useCallback(() => setFriendKey(null), []);

  const logout = useCallback(() => {
    clearSession();
    setSession(null);
  }, []);

  const invite = link?.kind === "join" ? link.secret : null;
  if (!session || switching) {
    if (link?.kind === "start")
      return (
        <Start
          key={link.secret}
          startKey={link.secret}
          loggedIn={session !== null}
          onStart={(s) => login(s, true)}
          onCancel={dropLink}
        />
      );
    return <Login key={invite} invite={invite} befriending={friendKey !== null} onLogin={login} onCancel={session ? dropLink : undefined} />;
  }
  return (
    <>
      <GameScreen key={session.token} session={session} onLogout={logout} />
      {link && (
        <SwitchHousehold
          key={link.secret}
          session={session}
          link={link}
          onStay={dropLink}
          onSwitch={() => setSwitching(true)}
          onLogout={logout}
        />
      )}
      {!link && friendKey && !friendLater && (
        <FriendLinkSheet
          key={friendKey}
          session={session}
          friendKey={friendKey}
          onClose={dropFriendKey}
          onLater={() => setFriendLater(true)}
          onLogout={logout}
        />
      )}
    </>
  );
}
