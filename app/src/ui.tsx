import { type ReactNode, useEffect, useState } from 'react';
import { ActivityIndicator, Pressable, StyleSheet, Text, View } from 'react-native';

export const color = {
  naranja: '#c2470a', verde: '#0b7a43', tinta: '#17191f', gris: '#5b606b', linea: '#d9dce2', fondo: '#f4f5f7', blanco: '#ffffff', amarillo: '#ffd23f', rojo: '#b3261e',
};
export const km = (m: number) => `${(m / 1000).toFixed(1)} km`;
export const pesos = (n: number) => `RD$${n.toLocaleString('en-US')}`;

type PropsBoton = { texto: string; alTocar: () => void; tipo?: 'lleno' | 'verde' | 'borde'; ocupado?: boolean };

export function Boton({ texto, alTocar, tipo = 'lleno', ocupado }: PropsBoton) {
  const borde = tipo === 'borde';
  return (
    <Pressable
      accessibilityRole="button"
      disabled={ocupado}
      onPress={alTocar}
      style={({ pressed }) => [
        s.boton,
        { backgroundColor: borde ? color.blanco : tipo === 'verde' ? color.verde : color.naranja },
        borde && s.borde,
        (pressed || ocupado) && { opacity: 0.6 },
      ]}>
      {ocupado ? <ActivityIndicator color={borde ? color.tinta : color.blanco} /> : <Text style={[s.botonTexto, borde && { color: color.tinta }]}>{texto}</Text>}
    </Pressable>
  );
}

/** Pide un segundo toque, para no terminar o cancelar un viaje por accidente. */
export function BotonSeguro({ confirmar, texto, alTocar, ...resto }: PropsBoton & { confirmar: string }) {
  const [armado, setArmado] = useState(false);
  useEffect(() => {
    if (!armado) return;
    const t = setTimeout(() => setArmado(false), 4000);
    return () => clearTimeout(t);
  }, [armado]);
  const tocar = () => {
    setArmado(!armado);
    if (armado) alTocar();
  };
  return <Boton {...resto} texto={armado ? confirmar : texto} alTocar={tocar} />;
}

export function Mensaje({ texto, alCerrar }: { texto: string | null; alCerrar: () => void }) {
  if (!texto) return null;
  return (
    <Pressable accessibilityRole="alert" onPress={alCerrar} style={s.mensaje}>
      <Text style={s.mensajeTexto}>{texto}</Text>
      <Text style={s.mensajeCerrar}>Cerrar</Text>
    </Pressable>
  );
}

export function Dato({ nombre, children }: { nombre: string; children: ReactNode }) {
  return (
    <View style={{ flex: 1 }}>
      <Text style={s.datoNombre}>{nombre}</Text>
      <Text style={s.datoValor}>{children}</Text>
    </View>
  );
}

const s = StyleSheet.create({
  boton: { minHeight: 60, borderRadius: 14, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 20 },
  borde: { borderWidth: 2, borderColor: color.linea },
  botonTexto: { color: color.blanco, fontSize: 20, fontWeight: '700', textAlign: 'center' },
  mensaje: { flexDirection: 'row', gap: 12, alignItems: 'center', backgroundColor: color.amarillo, borderRadius: 12, padding: 14 },
  mensajeTexto: { flex: 1, fontSize: 16, color: color.tinta, fontWeight: '600' },
  mensajeCerrar: { fontSize: 15, color: color.tinta, textDecorationLine: 'underline' },
  datoNombre: { fontSize: 15, color: color.gris },
  datoValor: { fontSize: 22, fontWeight: '700', color: color.tinta },
});
