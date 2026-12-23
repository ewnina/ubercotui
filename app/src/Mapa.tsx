import { useEffect, useRef } from 'react';
import { StyleSheet } from 'react-native';
import MapView, { Marker } from 'react-native-maps';
import type { Punto } from './tipos';
import { color } from './ui';

export type PropsMapa = { yo: Punto | null; recogida?: Punto; destino?: Punto };
const CENTRO = { lat: 19.0528, lon: -70.1494 };
const coord = (p: Punto) => ({ latitude: p.lat, longitude: p.lon });

export function Mapa({ yo, recogida, destino }: PropsMapa) {
  const mapa = useRef<MapView>(null);
  const hayYo = yo !== null;
  const clave = [recogida, destino].map((p) => (p ? `${p.lat},${p.lon}` : '')).join('|');

  // Encuadra al cambiar de viaje o al conocer la posición; después respeta cómo lo mueva el motorista.
  useEffect(() => {
    const puntos = [yo, recogida, destino].filter((p): p is Punto => !!p);
    if (puntos.length > 1) {
      mapa.current?.fitToCoordinates(puntos.map(coord), { edgePadding: { top: 70, right: 60, bottom: 60, left: 60 }, animated: true });
    } else if (puntos[0]) {
      mapa.current?.animateToRegion({ ...coord(puntos[0]), latitudeDelta: 0.02, longitudeDelta: 0.02 });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hayYo, clave]);

  return (
    <MapView ref={mapa} style={StyleSheet.absoluteFill} initialRegion={{ ...coord(CENTRO), latitudeDelta: 0.04, longitudeDelta: 0.04 }}>
      {yo && <Marker coordinate={coord(yo)} title="Tú" pinColor={color.naranja} />}
      {recogida && <Marker coordinate={coord(recogida)} title="Recoger aquí" pinColor={color.verde} />}
      {destino && <Marker coordinate={coord(destino)} title="Destino" pinColor="#2b3a8c" />}
    </MapView>
  );
}
