import { useCallback, useEffect, useState } from 'react';
import { ActivityIndicator, FlatList, StyleSheet, Text, View } from 'react-native';
import { api } from './api';
import type { Historial as Datos } from './tipos';
import { Boton, color, Dato, km, pesos } from './ui';

export function Historial({ token, alVolver }: { token: string; alVolver: () => void }) {
  const [datos, setDatos] = useState<Datos | null>(null);
  const [error, setError] = useState<string | null>(null);
  const cargar = useCallback(() => {
    setError(null);
    api.historial(token).then(setDatos, (e: Error) => setError(e.message));
  }, [token]);
  useEffect(cargar, [cargar]);

  return (
    <View style={s.caja}>
      <Text style={s.titulo}>Mis viajes</Text>
      {error ? (
        <>
          <Text style={s.texto}>{error}</Text>
          <Boton texto="Intentar otra vez" alTocar={cargar} />
        </>
      ) : !datos ? (
        <ActivityIndicator size="large" color={color.naranja} />
      ) : (
        <>
          <View style={s.hoy}>
            <Dato nombre="Ganado hoy">{pesos(datos.total_hoy)}</Dato>
            <Dato nombre="Viajes hoy">{datos.viajes_hoy}</Dato>
          </View>
          <FlatList
            style={{ flex: 1 }}
            data={datos.viajes}
            keyExtractor={(v) => String(v.id)}
            ListEmptyComponent={<Text style={s.texto}>Todavía no has terminado viajes.</Text>}
            renderItem={({ item: v }) => (
              <View style={s.viaje}>
                <View style={{ flex: 1 }}>
                  <Text style={s.destino}>{v.destino ?? 'Punto en el mapa'}</Text>
                  <Text style={s.texto}>
                    {new Date(v.terminado).toLocaleString('es-DO', { day: 'numeric', month: 'short', hour: 'numeric', minute: '2-digit' })} · {km(v.distancia_m)}
                    {v.calificacion ? ` · ${v.calificacion}` : ''}
                  </Text>
                </View>
                <Text style={s.destino}>{pesos(v.precio)}</Text>
              </View>
            )}
          />
        </>
      )}
      <Boton texto="Volver" tipo="borde" alTocar={alVolver} />
    </View>
  );
}

const s = StyleSheet.create({
  caja: { flex: 1, padding: 20, gap: 16 },
  titulo: { fontSize: 28, fontWeight: '800', color: color.tinta },
  hoy: { flexDirection: 'row', backgroundColor: color.blanco, borderRadius: 14, padding: 16 },
  viaje: { flexDirection: 'row', alignItems: 'center', gap: 12, paddingVertical: 14, borderBottomWidth: 1, borderColor: color.linea },
  destino: { fontSize: 18, fontWeight: '700', color: color.tinta },
  texto: { fontSize: 16, color: color.gris },
});
