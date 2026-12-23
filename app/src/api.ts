import type { Actual, Historial, Motorista, Viaje } from './tipos';

export const URL_API = (process.env.EXPO_PUBLIC_API_URL ?? '').replace(/\/+$/, '');
export const URL_WS = URL_API.replace(/^http/, 'ws') + '/motorista/ws';

export class ErrorApi extends Error {
  constructor(
    mensaje: string,
    readonly estado: number,
  ) {
    super(mensaje);
  }
}

async function pedir<T>(ruta: string, token?: string, cuerpo?: unknown): Promise<T> {
  if (!URL_API) throw new ErrorApi('Falta configurar la dirección del servidor.', 0);
  // El servidor gratis puede tardar cerca de un minuto en despertar.
  const corte = new AbortController();
  const reloj = setTimeout(() => corte.abort(), 75_000);
  try {
    const r = await fetch(URL_API + ruta, {
      method: cuerpo === undefined ? 'GET' : 'POST',
      headers: { 'Content-Type': 'application/json', ...(token ? { Authorization: `Bearer ${token}` } : {}) },
      body: cuerpo === undefined ? undefined : JSON.stringify(cuerpo),
      signal: corte.signal,
    });
    const datos = r.status === 204 ? null : await r.json().catch(() => null);
    if (!r.ok) throw new ErrorApi(datos?.error ?? 'El servidor no pudo responder. Intenta otra vez.', r.status);
    return datos as T;
  } catch (e) {
    if (e instanceof ErrorApi) throw e;
    throw new ErrorApi('No hay conexión con el servidor. Revisa tu internet.', 0);
  } finally {
    clearTimeout(reloj);
  }
}

export type AccionViaje = 'aceptar' | 'rechazar' | 'recoger' | 'terminar' | 'cancelar';

export const api = {
  entrar: (telefono: string, pin: string) =>
    pedir<{ token: string; motorista: Motorista }>('/motorista/entrar', undefined, { telefono, pin }),
  salir: (t: string) => pedir<null>('/motorista/salir', t, {}),
  estado: (t: string, conectado: boolean) => pedir<null>('/motorista/estado', t, { conectado }),
  actual: (t: string) => pedir<Actual>('/motorista/actual', t),
  historial: (t: string) => pedir<Historial>('/motorista/historial', t),
  viaje: (t: string, id: number, accion: AccionViaje) => pedir<{ viaje: Viaje | null }>(`/viajes/${id}/${accion}`, t, {}),
};
