import * as Location from 'expo-location';
import { useCallback, useEffect, useRef, useState } from 'react';
import { AppState, Vibration } from 'react-native';
import { type AccionViaje, api, ErrorApi, URL_WS } from './api';
import type { Actual, Aviso, Punto, Solicitud, SolicitudLocal, Viaje } from './tipos';

const LATIDO_MS = 15_000;
const local = (s: Solicitud): SolicitudLocal => ({ ...s, vence: Date.now() + s.segundos * 1000 });

/** Estado del motorista: situación inicial, avisos en vivo y ubicación. */
export function useMotorista(token: string, alCerrarSesion: () => void) {
  const [listo, setListo] = useState(false);
  const [conectado, setConectado] = useState(false);
  const [enLinea, setEnLinea] = useState(false);
  const [viaje, setViaje] = useState<Viaje | null>(null);
  const [solicitudes, setSolicitudes] = useState<SolicitudLocal[]>([]);
  const [posicion, setPosicion] = useState<Punto | null>(null);
  const [mensaje, setMensaje] = useState<string | null>(null);
  const [ocupado, setOcupado] = useState(false);

  const ws = useRef<WebSocket | null>(null);
  const ultima = useRef<Punto | null>(null);
  const cerrar = useRef(alCerrarSesion);
  cerrar.current = alCerrarSesion;

  const fallo = useCallback((e: unknown) => {
    if (e instanceof ErrorApi && e.estado === 401) cerrar.current();
    else setMensaje(e instanceof Error ? e.message : 'Algo salió mal.');
  }, []);

  const aplicar = useCallback((a: Actual) => {
    setConectado(a.conectado);
    setViaje(a.viaje);
    setSolicitudes(a.solicitudes.map(local));
  }, []);

  const refrescar = useCallback(async () => {
    try {
      aplicar(await api.actual(token));
      setListo(true);
      setMensaje(null);
    } catch (e) {
      fallo(e);
    }
  }, [token, aplicar, fallo]);

  useEffect(() => {
    void refrescar();
  }, [refrescar]);

  const activo = conectado || viaje !== null;

  const enviarPosicion = useCallback(() => {
    if (ultima.current && ws.current?.readyState === WebSocket.OPEN) {
      ws.current.send(JSON.stringify({ tipo: 'ubicacion', ...ultima.current }));
    }
  }, []);

  // Conexión en vivo, con reintentos cada vez más espaciados.
  useEffect(() => {
    if (!activo) return;
    let vivo = true;
    let intentos = 0;
    let reloj: ReturnType<typeof setTimeout> | undefined;

    const abrir = () => {
      const s = new WebSocket(URL_WS);
      ws.current = s;
      s.onopen = () => s.send(JSON.stringify({ tipo: 'entrar', token }));
      s.onmessage = (ev) => {
        if (ws.current !== s) return;
        const a = JSON.parse(String(ev.data)) as Aviso;
        switch (a.tipo) {
          case 'actual':
            intentos = 0;
            setEnLinea(true);
            aplicar(a);
            enviarPosicion();
            break;
          case 'solicitud':
            Vibration.vibrate([0, 500, 200, 500]);
            setSolicitudes((l) => [...l.filter((x) => x.viaje_id !== a.viaje_id), local(a)]);
            break;
          case 'solicitud_cerrada':
            setSolicitudes((l) => l.filter((x) => x.viaje_id !== a.viaje_id));
            break;
          case 'viaje_cancelado':
            Vibration.vibrate(800);
            setViaje((v) => (v?.id === a.viaje_id ? null : v));
            setMensaje('El viaje fue cancelado.');
            break;
          case 'sin_permiso':
            cerrar.current();
            break;
        }
      };
      s.onclose = () => {
        if (!vivo || ws.current !== s) return;
        setEnLinea(false);
        reloj = setTimeout(abrir, Math.min(15_000, 1000 * 2 ** intentos++));
      };
    };
    abrir();

    const latido = setInterval(enviarPosicion, LATIDO_MS);
    // Al volver a la app se reconecta enseguida: el sistema pudo cortar la conexión sin avisar.
    const estado = AppState.addEventListener('change', (e) => {
      if (e !== 'active') return;
      clearTimeout(reloj);
      intentos = 0;
      const vieja = ws.current;
      abrir();
      vieja?.close();
    });
    return () => {
      vivo = false;
      clearTimeout(reloj);
      clearInterval(latido);
      estado.remove();
      ws.current?.close();
      ws.current = null;
      setEnLinea(false);
    };
  }, [activo, token, aplicar, enviarPosicion]);

  useEffect(() => {
    if (!activo) return;
    let sub: Location.LocationSubscription | undefined;
    let vivo = true;
    (async () => {
      const permiso = await Location.requestForegroundPermissionsAsync();
      if (!permiso.granted) {
        setMensaje('Activa el permiso de ubicación para recibir viajes.');
        return;
      }
      const s = await Location.watchPositionAsync(
        { accuracy: Location.Accuracy.High, timeInterval: 5000, distanceInterval: 10 },
        ({ coords }) => {
          ultima.current = { lat: coords.latitude, lon: coords.longitude };
          setPosicion(ultima.current);
          enviarPosicion();
        },
      );
      if (vivo) sub = s;
      else s.remove();
    })().catch(() => setMensaje('No pudimos leer tu ubicación. Revisa que el GPS esté encendido.'));
    return () => {
      vivo = false;
      sub?.remove();
    };
  }, [activo, enviarPosicion]);

  const intentar = useCallback(
    async (tarea: () => Promise<void>) => {
      setOcupado(true);
      setMensaje(null);
      try {
        await tarea();
      } catch (e) {
        fallo(e);
      } finally {
        setOcupado(false);
      }
    },
    [fallo],
  );

  const cambiarEstado = (valor: boolean) =>
    intentar(async () => {
      if (valor && !(await Location.requestForegroundPermissionsAsync()).granted) {
        setMensaje('Activa el permiso de ubicación para recibir viajes.');
        return;
      }
      await api.estado(token, valor);
      setConectado(valor);
      if (!valor) setSolicitudes([]);
    });

  /** Devuelve el viaje actualizado, o null si la acción no se pudo hacer. */
  const accion = async (id: number, que: AccionViaje): Promise<Viaje | null> => {
    let resultado: Viaje | null = null;
    await intentar(async () => {
      if (que === 'aceptar' || que === 'rechazar') setSolicitudes((l) => l.filter((x) => x.viaje_id !== id));
      try {
        resultado = (await api.viaje(token, id, que)).viaje;
      } catch (e) {
        // La acción pudo llegar aunque fallara la respuesta: se muestra el motivo con la situación real.
        if (!(e instanceof ErrorApi && e.estado === 401)) await api.actual(token).then(aplicar, () => {});
        throw e;
      }
      if (que !== 'rechazar') setViaje(que === 'aceptar' || que === 'recoger' ? resultado : null);
    });
    return resultado;
  };

  const quitarVencida = useCallback((id: number) => setSolicitudes((l) => l.filter((x) => x.viaje_id !== id)), []);

  return {
    listo, conectado, enLinea, viaje, solicitud: viaje ? undefined : solicitudes[0], posicion, mensaje, ocupado,
    cambiarEstado, accion, quitarVencida, refrescar, cerrarMensaje: () => setMensaje(null),
  };
}
