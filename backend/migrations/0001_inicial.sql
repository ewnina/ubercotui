create schema if not exists extensions;
create extension if not exists postgis with schema extensions;

create table pasajeros (
  id bigint generated always as identity primary key,
  -- Identificador que da WhatsApp. El teléfono puede faltar si la persona usa nombre de usuario.
  wa_usuario text not null unique,
  telefono text unique,
  nombre text,
  paso text not null default 'inicio' check (paso in ('inicio', 'origen', 'destino')),
  origen geography(point, 4326),
  creado timestamptz not null default now()
);

create table motoristas (
  id bigint generated always as identity primary key,
  nombre text not null,
  telefono text not null unique,
  pin_hash text not null,
  placa text not null,
  activo boolean not null default true,
  conectado boolean not null default false,
  simulado boolean not null default false,
  ubicacion geography(point, 4326),
  ubicacion_en timestamptz,
  intentos int not null default 0,
  bloqueado_hasta timestamptz,
  creado timestamptz not null default now()
);
create index motoristas_ubicacion on motoristas using gist (ubicacion);

create table sesiones (
  token_hash text primary key,
  motorista_id bigint not null references motoristas on delete cascade,
  vence timestamptz not null
);

create table viajes (
  id bigint generated always as identity primary key,
  codigo text not null unique,
  pasajero_id bigint not null references pasajeros,
  motorista_id bigint references motoristas,
  origen geography(point, 4326) not null,
  destino geography(point, 4326) not null,
  destino_nombre text,
  distancia_m int not null,
  precio int not null,
  estado text not null default 'cotizado' check (estado in
    ('cotizado', 'buscando', 'asignado', 'en_curso', 'terminado', 'sin_motorista', 'cancelado')),
  ronda int not null default 0,
  ronda_vence timestamptz,
  calificacion text check (calificacion in ('bueno', 'regular', 'malo')),
  creado timestamptz not null default now(),
  terminado_en timestamptz
);
-- Garantías de la base: un viaje abierto por pasajero y uno activo por motorista.
create unique index un_viaje_por_pasajero on viajes (pasajero_id)
  where estado in ('cotizado', 'buscando', 'asignado', 'en_curso');
create unique index un_viaje_por_motorista on viajes (motorista_id)
  where estado in ('asignado', 'en_curso');
create index viajes_por_vencer on viajes (ronda_vence) where estado = 'buscando';

create table ofertas (
  viaje_id bigint not null references viajes on delete cascade,
  motorista_id bigint not null references motoristas,
  ronda int not null,
  respuesta text not null default 'pendiente' check (respuesta in
    ('pendiente', 'aceptada', 'rechazada', 'perdida', 'cancelada')),
  creado timestamptz not null default now(),
  primary key (viaje_id, motorista_id)
);
create index ofertas_por_motorista on ofertas (motorista_id) where respuesta = 'pendiente';

create table eventos_viaje (
  id bigint generated always as identity primary key,
  viaje_id bigint not null references viajes on delete cascade,
  estado text not null,
  en timestamptz not null default now()
);
create index eventos_por_viaje on eventos_viaje (viaje_id);

create table lugares (
  id bigint generated always as identity primary key,
  nombre text not null,
  ubicacion geography(point, 4326) not null,
  orden int not null default 0
);

create table ajustes (
  id int primary key default 1 check (id = 1),
  tarifa_base int not null default 50 check (tarifa_base >= 0),
  metros_incluidos int not null default 1000 check (metros_incluidos >= 0),
  precio_km int not null default 25 check (precio_km >= 0),
  factor_ruta float8 not null default 1.3 check (factor_ruta between 1 and 3),
  segundos_ronda int not null default 30 check (segundos_ronda between 5 and 300),
  motoristas_por_ronda int not null default 3 check (motoristas_por_ronda between 1 and 20),
  rondas int not null default 2 check (rondas between 1 and 10),
  radio_m int not null default 10000 check (radio_m between 100 and 100000)
);
insert into ajustes default values;

create table mensajes_whatsapp (
  id text primary key,
  recibido timestamptz not null default now()
);

-- Lugares de EJEMPLO con posiciones aproximadas: hay que reemplazarlos por los reales.
insert into lugares (nombre, ubicacion, orden) values
  ('Centro (ejemplo)', st_point(-70.1494, 19.0528)::geography, 1),
  ('Zona norte (ejemplo)', st_point(-70.1480, 19.0660)::geography, 2),
  ('Zona sur (ejemplo)', st_point(-70.1510, 19.0400)::geography, 3),
  ('Zona este (ejemplo)', st_point(-70.1330, 19.0540)::geography, 4),
  ('Zona oeste (ejemplo)', st_point(-70.1660, 19.0510)::geography, 5);

create view viajes_v with (security_invoker = true) as
select v.id, v.codigo, v.pasajero_id, v.motorista_id, v.destino_nombre, v.distancia_m, v.precio,
  v.estado, v.ronda, v.ronda_vence, v.calificacion, v.creado, v.terminado_en,
  st_y(v.origen::geometry) as origen_lat, st_x(v.origen::geometry) as origen_lon,
  st_y(v.destino::geometry) as destino_lat, st_x(v.destino::geometry) as destino_lon,
  p.nombre as pasajero_nombre, p.telefono as pasajero_telefono, p.wa_usuario as pasajero_wa,
  m.nombre as motorista_nombre, m.placa as motorista_placa,
  st_y(m.ubicacion::geometry) as motorista_lat, st_x(m.ubicacion::geometry) as motorista_lon
from viajes v join pasajeros p on p.id = v.pasajero_id left join motoristas m on m.id = v.motorista_id;

-- Supabase publica el esquema "public" por su API. Con RLS y sin políticas, solo entra el backend.
do $$ declare t text; begin
  for t in select unnest(array['pasajeros','motoristas','sesiones','viajes','ofertas','eventos_viaje',
    'lugares','ajustes','mensajes_whatsapp','_sqlx_migrations']) loop
    execute format('alter table %I enable row level security', t);
  end loop;
end $$;
