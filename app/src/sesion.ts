import * as SecureStore from 'expo-secure-store';
import type { Motorista } from './tipos';

export type Sesion = { token: string; motorista: Motorista };
const CLAVE = 'sesion';

export async function leerSesion(): Promise<Sesion | null> {
  try {
    const s = await SecureStore.getItemAsync(CLAVE);
    return s ? JSON.parse(s) : null;
  } catch {
    return null;
  }
}
export const guardarSesion = (s: Sesion) => SecureStore.setItemAsync(CLAVE, JSON.stringify(s));
export const borrarSesion = () => SecureStore.deleteItemAsync(CLAVE);
