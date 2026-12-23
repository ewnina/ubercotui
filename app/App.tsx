import { StatusBar } from 'expo-status-bar';
import { useCallback, useEffect, useState } from 'react';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import { api } from './src/api';
import { Entrar } from './src/Entrar';
import { Principal } from './src/Principal';
import { borrarSesion, guardarSesion, leerSesion, type Sesion } from './src/sesion';
import { color } from './src/ui';

export default function App() {
  // undefined = todavía leyendo la sesión guardada
  const [sesion, setSesion] = useState<Sesion | null | undefined>(undefined);
  useEffect(() => {
    void leerSesion().then(setSesion);
  }, []);

  const cerrar = useCallback(() => {
    setSesion(null);
    void borrarSesion();
  }, []);
  const salir = () => {
    if (sesion) void api.salir(sesion.token).catch(() => {});
    cerrar();
  };
  const entrar = (s: Sesion) => {
    setSesion(s);
    void guardarSesion(s);
  };

  return (
    <SafeAreaProvider>
      <StatusBar style="dark" />
      <SafeAreaView style={{ flex: 1, backgroundColor: color.fondo }}>
        {sesion === undefined ? null : sesion ? (
          <Principal key={sesion.token} sesion={sesion} alSalir={salir} alCerrarSesion={cerrar} />
        ) : (
          <Entrar alEntrar={entrar} />
        )}
      </SafeAreaView>
    </SafeAreaProvider>
  );
}
