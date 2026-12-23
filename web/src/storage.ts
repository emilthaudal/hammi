export type Session = { token: string; name: string };

const TOKEN_KEY = "hammi.token";
const NAME_KEY = "hammi.name";

export function loadSession(): Session | null {
  try {
    const token = localStorage.getItem(TOKEN_KEY);
    const name = localStorage.getItem(NAME_KEY);
    return token && name ? { token, name } : null;
  } catch {
    return null;
  }
}

export function saveSession(session: Session) {
  try {
    localStorage.setItem(TOKEN_KEY, session.token);
    localStorage.setItem(NAME_KEY, session.name);
  } catch {
    // Private mode or blocked storage: the session lasts until the tab closes.
  }
}

const FIRST_KEY = "hammi.first";

/** Whether this device has already looked if the pet is the first of its form. */
export function sawFirst(pet: number): boolean {
  try {
    return localStorage.getItem(FIRST_KEY) === String(pet);
  } catch {
    return true;
  }
}

export function setSawFirst(pet: number) {
  try {
    localStorage.setItem(FIRST_KEY, String(pet));
  } catch {
    // Not kept, and `sawFirst` says yes then.
  }
}

const WELCOME_KEY = "hammi.welcome";

/** Whether to say where the code is, after starting a household and until Settings was opened. */
export function loadWelcome(): boolean {
  try {
    return localStorage.getItem(WELCOME_KEY) !== null;
  } catch {
    return false;
  }
}

export function saveWelcome(show: boolean) {
  try {
    if (show) localStorage.setItem(WELCOME_KEY, "1");
    else localStorage.removeItem(WELCOME_KEY);
  } catch {
    // Not kept, so it isn't shown.
  }
}

const FRIEND_KEY = "hammi.friend";

/** The key from a friend link that hasn't been answered yet. */
export function loadFriendKey(): string | null {
  try {
    return localStorage.getItem(FRIEND_KEY);
  } catch {
    return null;
  }
}

export function saveFriendKey(key: string | null) {
  try {
    if (key) localStorage.setItem(FRIEND_KEY, key);
    else localStorage.removeItem(FRIEND_KEY);
  } catch {
    // Not kept, so it lasts until the tab closes.
  }
}

export function clearSession() {
  saveWelcome(false);
  try {
    localStorage.removeItem(TOKEN_KEY);
    localStorage.removeItem(NAME_KEY);
  } catch {
    // Nothing stored, nothing to clear.
  }
}
