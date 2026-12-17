import { createContext, useContext } from 'react';
import type { Language } from '../i18n';
import type { Me } from './types';

export interface Session {
  me: Me;
  changeLanguage: (language: Language) => void;
  logout: () => void;
}

export const SessionContext = createContext<Session | null>(null);

export function useSession(): Session {
  const session = useContext(SessionContext);
  if (!session) throw new Error('useSession fora da área autenticada');
  return session;
}
