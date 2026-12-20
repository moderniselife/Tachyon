import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { api, PROFILE_KEY, setUnauthorizedHandler, TOKEN_KEY } from '../api/client';
import type { LoginResponse, Profile, User } from '../api/types';
import { readJson, readStore, writeJson, writeStore } from './storage';

interface Auth {
  token: string | null;
  user: User | null;
  profiles: Profile[];
  profileId: string | null;
  profile: Profile | null;
  /** `code`: the authenticator code, for accounts with two-factor sign-in. */
  login: (username: string, password: string, code?: string) => Promise<LoginResponse>;
  setup: (username: string, password: string) => Promise<LoginResponse>;
  /** Signs in with a session the server already made (a phone signed this device in). */
  adoptLogin: (res: LoginResponse) => void;
  logout: () => void;
  /** Switch profile. The server issues a token bound to it, so a PIN-protected profile can't
   *  be reached from another profile's session without its PIN. */
  selectProfile: (id: string, pin?: string) => Promise<void>;
  /** Adds a profile to the account and switches to it. */
  addProfile: (name: string, maxRating?: string | null) => Promise<void>;
  setProfileRating: (id: string, maxRating: string | null) => Promise<void>;
  /** Renames one of the account's profiles (never the sign-in name). */
  renameProfile: (id: string, name: string) => Promise<void>;
  /** Changes a profile's name, colour and/or icon (what is left out stays; an empty icon goes back to the letter). */
  editProfile: (id: string, change: { name?: string; color?: string; icon?: string }) => Promise<void>;
  /** The account's profiles have been fetched since the app opened (the default may have changed elsewhere). */
  profilesFresh: boolean;
  /** Opened in the default profile this app start. */
  startDone: boolean;
  /** Make a profile the one the account's apps open in (`null`: ask again). */
  setDefaultProfile: (id: string | null) => Promise<void>;
}

/** The profile Tachyon opens in without asking: the account's default, unless it needs a PIN. */
export function startProfile(profiles: Profile[]): Profile | null {
  return profiles.find((p) => p.isDefault && !p.hasPin) ?? null;
}

/** "Who's watching?" shows once per app start (browser session), unless switched off. */
export const ASK_PROFILE_KEY = 'tachyon.askProfile';
const PICKED_KEY = 'tachyon.profilePicked';
export const askProfileOnStart = () => readStore(ASK_PROFILE_KEY) !== 'off';
export function profilePickedThisSession(): boolean {
  try {
    return sessionStorage.getItem(PICKED_KEY) === '1';
  } catch {
    return true;
  }
}
export function markProfilePicked(): void {
  try {
    sessionStorage.setItem(PICKED_KEY, '1');
  } catch {
    /* private mode: just don't ask again */
  }
}

const Ctx = createContext<Auth | null>(null);
const USER_KEY = 'tachyon.user';
const PROFILES_KEY = 'tachyon.profiles';

export function AuthProvider({ children }: { children: ReactNode }) {
  const qc = useQueryClient();
  const [token, setToken] = useState<string | null>(() => readStore(TOKEN_KEY));
  const [user, setUser] = useState<User | null>(() => readJson<User | null>(USER_KEY, null));
  const [profiles, setProfiles] = useState<Profile[]>(() => readJson<Profile[]>(PROFILES_KEY, []));
  const [profileId, setProfileId] = useState<string | null>(() => readStore(PROFILE_KEY));
  const [profilesFresh, setProfilesFresh] = useState(false);
  // bumped when the default profile has been opened, so the app re-renders past the wait
  const [startDone, setStartDone] = useState(false);

  const logout = useCallback(() => {
    // End the session on the server too, so the token is dead even if a copy of it is around.
    if (readStore(TOKEN_KEY)) api.post('/account/sign-out', {}).catch(() => undefined);
    writeStore(TOKEN_KEY, null);
    writeStore(PROFILE_KEY, null);
    writeStore(USER_KEY, null);
    writeStore(PROFILES_KEY, null);
    setToken(null);
    setUser(null);
    setProfiles([]);
    setProfileId(null);
    qc.clear();
  }, [qc]);

  // The profiles as they are now (a default chosen on another device), once per app start.
  useEffect(() => {
    if (!token || !user || profilesFresh) return;
    let live = true;
    const settle = () => { if (live) setProfilesFresh(true); };
    const t = setTimeout(settle, 2500); // a slow server doesn't hold the app up
    api.get<LoginResponse>('/auth/me').then((res) => {
      if (!live) return;
      writeJson(PROFILES_KEY, res.profiles);
      setProfiles(res.profiles);
      settle();
    }, settle);
    return () => { live = false; clearTimeout(t); };
  }, [token, user, profilesFresh]);

  // A session handed over by a native app has a token but no account details yet.
  useEffect(() => {
    if (!token || user) return;
    let live = true;
    api.get<LoginResponse>('/auth/me').then((res) => {
      if (!live) return;
      writeJson(USER_KEY, res.user);
      writeJson(PROFILES_KEY, res.profiles);
      setUser(res.user);
      setProfiles(res.profiles);
    }).catch(() => {});
    return () => { live = false; };
  }, [token, user]);

  useEffect(() => {
    setUnauthorizedHandler(logout);
    return () => setUnauthorizedHandler(null);
  }, [logout]);

  const adoptLogin = useCallback(
    (res: LoginResponse) => {
      writeStore(TOKEN_KEY, res.token);
      writeJson(USER_KEY, res.user);
      writeJson(PROFILES_KEY, res.profiles);
      // Without a stored profile the server falls back to the user's first one.
      writeStore(PROFILE_KEY, null);
      qc.clear();
      setToken(res.token);
      setUser(res.user);
      setProfiles(res.profiles);
      setProfileId(null);
    },
    [qc],
  );

  const authenticate = useCallback(
    async (path: string, username: string, password: string, code?: string) => {
      const res = await api.post<LoginResponse>(path, code ? { username, password, code } : { username, password });
      adoptLogin(res);
      return res;
    },
    [adoptLogin],
  );

  const login = useCallback((u: string, p: string, code?: string) => authenticate('/auth/login', u, p, code), [authenticate]);
  const setup = useCallback((u: string, p: string) => authenticate('/auth/setup', u, p), [authenticate]);

  const selectProfile = useCallback(
    async (id: string, pin?: string) => {
      const res = await api.post<LoginResponse>('/auth/profile', { profileId: id, pin });
      writeStore(TOKEN_KEY, res.token);
      writeJson(USER_KEY, res.user);
      writeJson(PROFILES_KEY, res.profiles);
      writeStore(PROFILE_KEY, id);
      setToken(res.token);
      setUser(res.user);
      setProfiles(res.profiles);
      setProfileId(id);
      qc.clear();
    },
    [qc],
  );

  const addProfile = useCallback(
    async (name: string, maxRating?: string | null) => {
      const res = await api.post<LoginResponse>('/profiles', maxRating ? { name: name.trim(), maxRating } : { name: name.trim() });
      writeJson(PROFILES_KEY, res.profiles);
      setProfiles(res.profiles);
      const made = res.profiles.find((p) => p.name === name.trim());
      if (made) await selectProfile(made.id);
    },
    [selectProfile],
  );

  const setProfileRating = useCallback(async (id: string, maxRating: string | null) => {
    await api.put(`/profiles/${encodeURIComponent(id)}/rating`, { maxRating });
    const res = await api.get<LoginResponse>('/auth/me');
    writeJson(PROFILES_KEY, res.profiles);
    setProfiles(res.profiles);
  }, []);

  const editProfile = useCallback(async (id: string, change: { name?: string; color?: string; icon?: string }) => {
    const body = { ...change, ...(change.name !== undefined ? { name: change.name.trim() } : {}) };
    const res = await api.patch<LoginResponse>(`/profiles/${encodeURIComponent(id)}`, body);
    writeJson(PROFILES_KEY, res.profiles);
    setProfiles(res.profiles);
  }, []);
  const renameProfile = useCallback((id: string, name: string) => editProfile(id, { name }), [editProfile]);

  const setDefaultProfile = useCallback(async (id: string | null) => {
    const current = profiles.find((p) => p.isDefault);
    const target = id ?? current?.id;
    if (!target) return;
    const res = await api.put<LoginResponse>(`/profiles/${encodeURIComponent(target)}/default`, { default: id != null });
    writeJson(PROFILES_KEY, res.profiles);
    setProfiles(res.profiles);
  }, [profiles]);

  // Opening Tachyon: straight into the account's default profile, once per app start.
  const started = useRef(false);
  useEffect(() => {
    if (started.current || !token || profiles.length === 0 || !profilesFresh) return;
    // only when the app opens: choosing a default later (on the picker, in Settings) doesn't switch
    started.current = true;
    const def = startProfile(profiles);
    if (!def || profilePickedThisSession()) return;
    const opened = () => { markProfilePicked(); setStartDone(true); };
    if (def.id === (profileId ?? profiles[0]?.id)) opened();
    // can't switch (offline, say): carry on as the current profile
    else selectProfile(def.id).then(opened, () => { markProfilePicked(); setStartDone(true); });
  }, [token, profiles, profileId, selectProfile, profilesFresh]);

  const profile = profiles.find((p) => p.id === (profileId ?? profiles[0]?.id)) ?? null;
  const value = useMemo(
    () => ({ token, user, profiles, profileId, profile, login, setup, adoptLogin, logout, selectProfile, addProfile, setProfileRating, renameProfile, editProfile, setDefaultProfile, profilesFresh, startDone }),
    [token, user, profiles, profileId, profile, login, setup, adoptLogin, logout, selectProfile, addProfile, setProfileRating, renameProfile, editProfile, setDefaultProfile, profilesFresh, startDone],
  );
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}

export function useAuth(): Auth {
  const v = useContext(Ctx);
  if (!v) throw new Error('AuthProvider missing');
  return v;
}
