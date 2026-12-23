# Motores Cotuí

Demo para pedir un motor (motoconcho) por WhatsApp. El pasajero usa WhatsApp, el motorista una app y el administrador un panel web.

| Carpeta | Contenido | Estado |
| --- | --- | --- |
| `backend/` | Rust (Axum) con PostgreSQL y PostGIS: bot, reglas del viaje y API | Listo para probar |
| `app/` | App del motorista en React Native (Expo) | Lista para probar en el teléfono |
| `web/` | Panel y mapa del pasajero en React | Pendiente |

## Probar en tu computadora

Necesitas Rust y PostgreSQL 15 o posterior con PostGIS.

```bash
createdb motores
cd backend
cp .env.example .env      # completa los valores
set -a; . ./.env; set +a
cargo run
```

Las tablas se crean solas al arrancar. Sin claves de WhatsApp, los mensajes salen en el registro.

## App del motorista

Necesitas Node 22 y [Expo Go](https://expo.dev/go) para el SDK 58 en el teléfono.

```bash
cd app
npm install
cp .env.example .env      # pon la dirección del backend
npx expo start
```

Escanea el código QR con el teléfono. Primero crea el motorista:

```bash
curl -X POST "$URL_PUBLICA/admin/motoristas" -H "Authorization: Bearer $ADMIN_CLAVE" \
  -H "Content-Type: application/json" \
  -d '{"nombre":"Juan","telefono":"8095550000","placa":"K123456","pin":"1234"}'
```

El teléfono se guarda solo con números. La app envía la ubicación mientras está abierta.

## Pruebas

Cada prueba crea y borra su propia base. El usuario necesita permiso para crear bases y extensiones.

```bash
cd backend
PRUEBAS_URL=postgres://usuario:clave@localhost cargo test
```

## Publicar

1. Supabase: crea un proyecto y copia la conexión del **Session pooler** (puerto 5432). El *Transaction pooler* no sirve con este backend.
2. Railway: crea un servicio con este repositorio. Usa el `Dockerfile` de la raíz, así que deja vacíos *Root Directory* y los comandos. Agrega las variables de `backend/.env.example` y genera un dominio público. En Render también funciona, con `render.yaml`.
3. Meta: en la configuración de WhatsApp, usa `https://TU-DOMINIO/whatsapp/webhook` y suscribe el campo `messages`.

## API

| Ruta | Uso |
| --- | --- |
| `GET /salud` | Comprueba el servicio y la base |
| `GET, POST /whatsapp/webhook` | Verificación y mensajes de Meta |
| `POST /motorista/entrar` | `{telefono, pin}` devuelve el token |
| `POST /motorista/salir` · `POST /motorista/estado` | Cerrar sesión · `{conectado}` |
| `GET /motorista/actual` · `GET /motorista/historial` | Situación actual · viajes y total del día |
| `GET /motorista/ws` | Conexión en vivo. Primero `{"tipo":"entrar","token":"…"}`, luego `{"tipo":"ubicacion","lat":…,"lon":…}` |
| `POST /viajes/{id}/aceptar`, `rechazar`, `recoger`, `terminar`, `cancelar` | Acciones del motorista |
| `GET /seguimiento/{codigo}` | Mapa del pasajero mientras el viaje está abierto |
| `/admin/viajes`, `/admin/motoristas`, `/admin/ajustes`, `/admin/lugares` | Panel, con `Authorization: Bearer ADMIN_CLAVE` |

La app debe enviar la ubicación al menos cada 30 segundos: a los 60 sin ubicación, el motorista deja de recibir solicitudes.

## Límites conocidos

- Un solo servidor: las conexiones en vivo se guardan en memoria.
- La distancia es línea recta por 1.3, no una ruta real.
- La tarifa y los lugares son de ejemplo. Se cambian por `/admin/ajustes` y `/admin/lugares`.
