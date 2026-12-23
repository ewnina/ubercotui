import { useKeepAwake } from 'expo-keep-awake';
import { useEffect, useState } from 'react';
import { ActivityIndicator, Linking, Pressable, StyleSheet, Text, View } from 'react-native';
import { Historial } from './Historial';
import { Mapa } from './Mapa';
import type { Sesion } from './sesion';
import type { Punto, SolicitudLocal, Viaje } from './tipos';
import { Boton, BotonSeguro, color, Dato, km, Mensaje, pesos } from './ui';
import { useMotorista } from './useMotorista';

export function Principal({ sesion, alSalir, alCerrarSesion }: { sesion: Sesion; alSalir: () => void; alCerrarSesion: () => void }) {
  const m = useMotorista(sesion.token, alCerrarSesion);
  const [historial, setHistorial] = useState(false);
  const [cobro, setCobro] = useState<Viaje | null>(null);

  // Un viaje o una solicitud siempre tienen prioridad sobre el historial.
  const interrumpe = !!m.viaje || !!m.solicitud;
  useEffect(() => {
    if (interrumpe) setHistorial(false);
  }, [interrumpe]);

  if (!m.listo) {
    return (
      <View style={s.centro}>
        {m.mensaje ? (
          <>
            <Text style={s.texto}>{m.mensaje}</Text>
            <Boton texto="Intentar otra vez" alTocar={m.refrescar} />
            <Boton texto="Salir" tipo="borde" alTocar={alCerrarSesion} />
          </>
        ) : (
          <>
            <ActivityIndicator size="large" color={color.naranja} />
            <Text style={s.texto}>Conectando con el servidor. Puede tardar cerca de un minuto.</Text>
          </>
        )}
      </View>
    );
  }
  if (historial && !interrumpe) return <Historial token={sesion.token} alVolver={() => setHistorial(false)} />;

  const v = m.viaje;
  const sol = m.solicitud;
  const recogida: Punto | undefined = sol?.origen ?? (v?.estado === 'asignado' ? { lat: v.origen_lat, lon: v.origen_lon } : undefined);
  const destino: Punto | undefined = sol?.destino ?? (v ? { lat: v.destino_lat, lon: v.destino_lon } : undefined);

  return (
    <View style={{ flex: 1 }}>
      {(m.conectado || v) && <PantallaEncendida />}
      <View style={s.barra}>
        <View style={{ flex: 1 }}>
          <Text style={s.nombre}>{sesion.motorista.nombre}</Text>
          <Text style={s.placa}>Placa {sesion.motorista.placa}</Text>
        </View>
        {!v && !sol && (
          <Pressable accessibilityRole="button" onPress={() => setHistorial(true)} style={s.enlace}>
            <Text style={s.enlaceTexto}>Mis viajes</Text>
          </Pressable>
        )}
      </View>
      <View style={{ flex: 1 }}>
        <Mapa yo={m.posicion} recogida={recogida} destino={destino} />
      </View>
      <View style={s.panel}>
        <Mensaje texto={m.mensaje} alCerrar={m.cerrarMensaje} />
        {(m.conectado || v) && !m.enLinea && <Text style={s.sinRed}>Sin conexión. Reconectando.</Text>}
        {v ? (
          <EnViaje
            v={v}
            ocupado={m.ocupado}
            recoger={() => m.accion(v.id, 'recoger')}
            cancelar={() => m.accion(v.id, 'cancelar')}
            terminar={async () => {
              const fin = await m.accion(v.id, 'terminar');
              if (fin) setCobro(fin);
            }}
          />
        ) : sol ? (
          <VerSolicitud
            key={sol.viaje_id}
            sol={sol}
            ocupado={m.ocupado}
            aceptar={() => {
              setCobro(null);
              void m.accion(sol.viaje_id, 'aceptar');
            }}
            rechazar={() => m.accion(sol.viaje_id, 'rechazar')}
            vencio={() => m.quitarVencida(sol.viaje_id)}
          />
        ) : cobro ? (
          <>
            <Text style={s.texto}>Viaje terminado. Cobra en efectivo:</Text>
            <Text style={s.precio}>{pesos(cobro.precio)}</Text>
            <Boton texto="Listo" tipo="verde" alTocar={() => setCobro(null)} />
          </>
        ) : m.conectado ? (
          <>
            <Text style={s.titulo}>Esperando viajes</Text>
            <Text style={s.texto}>Deja la app abierta para recibir solicitudes.</Text>
            <Boton texto="Desconectarme" tipo="borde" ocupado={m.ocupado} alTocar={() => m.cambiarEstado(false)} />
          </>
        ) : (
          <>
            <Text style={s.titulo}>Estás desconectado</Text>
            <Boton texto="Conectarme" tipo="verde" ocupado={m.ocupado} alTocar={() => m.cambiarEstado(true)} />
            <Boton texto="Cerrar sesión" tipo="borde" alTocar={alSalir} />
          </>
        )}
      </View>
    </View>
  );
}

function PantallaEncendida() {
  useKeepAwake();
  return null;
}

function VerSolicitud({ sol, ocupado, aceptar, rechazar, vencio }: { sol: SolicitudLocal; ocupado: boolean; aceptar: () => void; rechazar: () => void; vencio: () => void }) {
  const [quedan, setQuedan] = useState(() => Math.ceil((sol.vence - Date.now()) / 1000));
  useEffect(() => {
    const t = setInterval(() => setQuedan(Math.ceil((sol.vence - Date.now()) / 1000)), 250);
    return () => clearInterval(t);
  }, [sol.vence]);
  useEffect(() => {
    if (quedan <= 0) vencio();
  }, [quedan, vencio]);

  return (
    <>
      <View style={s.fila}>
        <Text style={s.titulo}>Nuevo viaje</Text>
        <Text style={s.reloj}>{Math.max(0, quedan)} s</Text>
      </View>
      <Text style={s.precio}>{pesos(sol.precio)}</Text>
      <View style={s.fila}>
        <Dato nombre="Destino">{sol.destino.nombre ?? 'Punto en el mapa'}</Dato>
        <Dato nombre="Distancia">{km(sol.distancia_m)}</Dato>
      </View>
      <Boton texto="Aceptar" tipo="verde" ocupado={ocupado} alTocar={aceptar} />
      <Boton texto="Rechazar" tipo="borde" ocupado={ocupado} alTocar={rechazar} />
    </>
  );
}

function EnViaje({ v, ocupado, recoger, terminar, cancelar }: { v: Viaje; ocupado: boolean; recoger: () => void; terminar: () => void; cancelar: () => void }) {
  const camino = v.estado === 'asignado';
  const [lat, lon] = camino ? [v.origen_lat, v.origen_lon] : [v.destino_lat, v.destino_lon];
  const abrir = (url: string) => Linking.openURL(url).catch(() => {});
  return (
    <>
      <Text style={s.titulo}>{camino ? 'Ve a recoger al pasajero' : 'Lleva al pasajero'}</Text>
      <View style={s.fila}>
        <Dato nombre="Pasajero">{v.pasajero_nombre ?? 'Sin nombre'}</Dato>
        <Dato nombre="Cobrar">{pesos(v.precio)}</Dato>
      </View>
      <Text style={s.texto}>Destino: {v.destino_nombre ?? 'punto en el mapa'}</Text>
      <View style={s.fila}>
        <View style={{ flex: 1 }}>
          <Boton texto="Cómo llegar" tipo="borde" alTocar={() => abrir(`https://www.google.com/maps/dir/?api=1&destination=${lat},${lon}`)} />
        </View>
        {v.pasajero_telefono && (
          <View style={{ flex: 1 }}>
            <Boton texto="Escribirle" tipo="borde" alTocar={() => abrir(`https://wa.me/${v.pasajero_telefono}`)} />
          </View>
        )}
      </View>
      {camino ? (
        <>
          <BotonSeguro texto="Ya lo recogí" confirmar="Toca otra vez: ya va conmigo" ocupado={ocupado} alTocar={recoger} />
          <BotonSeguro texto="No puedo ir" confirmar="Toca otra vez para cancelar" tipo="borde" ocupado={ocupado} alTocar={cancelar} />
        </>
      ) : (
        <BotonSeguro texto="Terminar viaje" confirmar="Toca otra vez: ya llegamos" tipo="verde" ocupado={ocupado} alTocar={terminar} />
      )}
    </>
  );
}

const s = StyleSheet.create({
  centro: { flex: 1, justifyContent: 'center', padding: 24, gap: 16 },
  barra: { flexDirection: 'row', alignItems: 'center', paddingHorizontal: 20, paddingVertical: 12, backgroundColor: color.blanco },
  nombre: { fontSize: 20, fontWeight: '700', color: color.tinta },
  placa: { fontSize: 15, color: color.gris },
  enlace: { minHeight: 48, justifyContent: 'center', paddingHorizontal: 8 },
  enlaceTexto: { fontSize: 17, fontWeight: '700', color: color.naranja },
  panel: { padding: 20, gap: 12, backgroundColor: color.blanco, borderTopLeftRadius: 20, borderTopRightRadius: 20, marginTop: -20 },
  fila: { flexDirection: 'row', gap: 12, alignItems: 'center', justifyContent: 'space-between' },
  titulo: { fontSize: 24, fontWeight: '800', color: color.tinta },
  texto: { fontSize: 17, color: color.gris },
  precio: { fontSize: 44, fontWeight: '800', color: color.verde },
  reloj: { fontSize: 24, fontWeight: '800', color: color.rojo, fontVariant: ['tabular-nums'] },
  sinRed: { fontSize: 16, fontWeight: '700', color: color.rojo },
});
