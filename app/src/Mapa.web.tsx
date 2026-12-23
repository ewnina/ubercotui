// El mapa real solo existe en el teléfono. En el navegador se muestran las posiciones en texto.
import { StyleSheet, Text, View } from 'react-native';
import type { PropsMapa } from './Mapa';

export function Mapa({ yo, recogida, destino }: PropsMapa) {
  const t = (p?: { lat: number; lon: number } | null) => (p ? `${p.lat.toFixed(4)}, ${p.lon.toFixed(4)}` : 'sin dato');
  return (
    <View style={[StyleSheet.absoluteFill, { backgroundColor: '#dfe7da', padding: 20, justifyContent: 'center' }]}>
      <Text>{`Mapa (solo en el teléfono)\nTú: ${t(yo)}\nRecoger: ${t(recogida)}\nDestino: ${t(destino)}`}</Text>
    </View>
  );
}
