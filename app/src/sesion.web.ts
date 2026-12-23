// Solo para revisar la app en el navegador: la sesión dura mientras la pestaña esté abierta.
import type { Sesion } from './sesion';

export type { Sesion };
const CLAVE = 'sesion';

export async function leerSesion(): Promise<Sesion | null> {
  const s = sessionStorage.getItem(CLAVE);
  return s ? JSON.parse(s) : null;
}
export async function guardarSesion(s: Sesion) {
  sessionStorage.setItem(CLAVE, JSON.stringify(s));
}
export async function borrarSesion() {
  sessionStorage.removeItem(CLAVE);
}
