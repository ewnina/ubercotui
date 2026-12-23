export type Punto = { lat: number; lon: number };

export type Motorista = { id: number; nombre: string; placa: string };

export type Viaje = {
  id: number;
  estado: 'asignado' | 'en_curso' | 'terminado';
  precio: number;
  distancia_m: number;
  destino_nombre: string | null;
  origen_lat: number;
  origen_lon: number;
  destino_lat: number;
  destino_lon: number;
  pasajero_nombre: string | null;
  pasajero_telefono: string | null;
};

export type Solicitud = {
  viaje_id: number;
  precio: number;
  distancia_m: number;
  origen: Punto;
  destino: Punto & { nombre: string | null };
  segundos: number;
};
/** `vence` usa el reloj del teléfono, por si está desajustado respecto al servidor. */
export type SolicitudLocal = Solicitud & { vence: number };

export type Actual = { conectado: boolean; viaje: Viaje | null; solicitudes: Solicitud[] };

export type Historial = {
  viajes_hoy: number;
  total_hoy: number;
  viajes: { id: number; destino: string | null; distancia_m: number; precio: number; calificacion: string | null; terminado: string }[];
};

export type Aviso =
  | ({ tipo: 'actual' } & Actual)
  | ({ tipo: 'solicitud' } & Solicitud)
  | { tipo: 'solicitud_cerrada'; viaje_id: number; motivo: string }
  | { tipo: 'viaje_cancelado'; viaje_id: number }
  | { tipo: 'sin_permiso' };
