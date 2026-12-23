import { useState } from 'react';
import { KeyboardAvoidingView, Platform, ScrollView, StyleSheet, Text, TextInput } from 'react-native';
import { api } from './api';
import type { Sesion } from './sesion';
import { Boton, color, Mensaje } from './ui';

export function Entrar({ alEntrar }: { alEntrar: (s: Sesion) => void }) {
  const [telefono, setTelefono] = useState('');
  const [pin, setPin] = useState('');
  const [ocupado, setOcupado] = useState(false);
  const [mensaje, setMensaje] = useState<string | null>(null);

  const entrar = async () => {
    if (ocupado) return;
    const numero = telefono.replace(/\D/g, '');
    if (!numero || !pin) return setMensaje('Escribe tu teléfono y tu PIN.');
    setOcupado(true);
    setMensaje(null);
    try {
      alEntrar(await api.entrar(numero, pin));
    } catch (e) {
      setMensaje(e instanceof Error ? e.message : 'No pudimos entrar.');
      setOcupado(false);
    }
  };

  return (
    <KeyboardAvoidingView style={{ flex: 1 }} behavior={Platform.OS === 'ios' ? 'padding' : undefined}>
      <ScrollView contentContainerStyle={s.caja} keyboardShouldPersistTaps="handled">
        <Text style={s.titulo}>Motores Cotuí</Text>
        <Text style={s.ayuda}>Entra con el teléfono y el PIN que te dio el administrador.</Text>
        <Mensaje texto={mensaje} alCerrar={() => setMensaje(null)} />
        <Text style={s.etiqueta}>Teléfono</Text>
        <TextInput style={s.campo} accessibilityLabel="Teléfono" value={telefono} onChangeText={setTelefono} keyboardType="phone-pad" autoComplete="tel" maxLength={20} />
        <Text style={s.etiqueta}>PIN</Text>
        <TextInput style={s.campo} accessibilityLabel="PIN" value={pin} onChangeText={setPin} keyboardType="number-pad" secureTextEntry maxLength={8} onSubmitEditing={entrar} />
        <Boton texto="Entrar" alTocar={entrar} ocupado={ocupado} />
        {ocupado && <Text style={s.ayuda}>La primera vez puede tardar cerca de un minuto.</Text>}
      </ScrollView>
    </KeyboardAvoidingView>
  );
}

const s = StyleSheet.create({
  caja: { flexGrow: 1, justifyContent: 'center', padding: 24, gap: 12 },
  titulo: { fontSize: 36, fontWeight: '800', color: color.naranja },
  ayuda: { fontSize: 17, color: color.gris, marginBottom: 8 },
  etiqueta: { fontSize: 16, fontWeight: '600', color: color.tinta },
  campo: { minHeight: 56, borderWidth: 2, borderColor: color.linea, borderRadius: 12, paddingHorizontal: 16, fontSize: 20, color: color.tinta, backgroundColor: color.blanco, marginBottom: 8 },
});
