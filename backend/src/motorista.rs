//! API de la app del motorista.
use crate::{
    Ctx,
    error::Error,
    viajes::{self, Punto, Viaje},
};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::{
    Json, Router,
    extract::{
        FromRequestParts, Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{StatusCode, request::Parts},
    response::Response,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

pub fn rutas() -> Router<Ctx> {
    Router::new()
        .route("/motorista/entrar", post(entrar))
        .route("/motorista/salir", post(salir))
        .route("/motorista/estado", post(cambiar_estado))
        .route("/motorista/actual", get(actual))
        .route("/motorista/historial", get(historial))
        .route("/motorista/ws", get(ws))
        .route("/viajes/{id}/{accion}", post(accion))
}

fn huella(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}
pub fn pin_valido(pin: &str) -> bool {
    (4..=8).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}
pub async fn cifrar_pin(pin: String) -> Result<String, Error> {
    tokio::task::spawn_blocking(move || Argon2::default().hash_password(pin.as_bytes()).map(|h| h.to_string()))
        .await
        .map_err(|e| Error::Interno(e.to_string()))?
        .map_err(|e| Error::Interno(e.to_string()))
}
async fn comprobar_pin(pin: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash).is_ok_and(|h| Argon2::default().verify_password(pin.as_bytes(), &h).is_ok())
    })
    .await
    .unwrap_or(false)
}

async fn motorista_de(app: &Ctx, token: &str) -> Result<i64, Error> {
    sqlx::query_scalar(
        "select m.id from sesiones s join motoristas m on m.id = s.motorista_id
        where s.token_hash = $1 and s.vence > now() and m.activo",
    )
    .bind(huella(token))
    .fetch_optional(&app.pool)
    .await?
    .ok_or_else(Error::sin_permiso)
}

pub fn token_de(parts: &Parts) -> Option<&str> {
    parts.headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")
}

/// Motorista con sesión válida.
pub struct Sesion(pub i64);
impl FromRequestParts<Ctx> for Sesion {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, app: &Ctx) -> Result<Self, Error> {
        let token = token_de(parts).ok_or_else(Error::sin_permiso)?;
        Ok(Self(motorista_de(app, token).await?))
    }
}

#[derive(Deserialize)]
struct Entrar {
    telefono: String,
    pin: String,
}

async fn entrar(State(app): State<Ctx>, Json(e): Json<Entrar>) -> Result<Json<Value>, Error> {
    let malo = || Error::Http(StatusCode::UNAUTHORIZED, "Teléfono o PIN incorrecto");
    // Suma el intento antes de comprobar, para que intentos simultáneos no esquiven el límite.
    let fila: Option<(i64, String, String, String)> = sqlx::query_as(
        "update motoristas set
           intentos = case when intentos >= 5 then 1 else intentos + 1 end,
           bloqueado_hasta = case when intentos = 4 then now() + interval '15 minutes' end
         where telefono = $1 and activo and not simulado and (bloqueado_hasta is null or bloqueado_hasta < now())
         returning id, pin_hash, nombre, placa",
    )
    .bind(e.telefono.trim())
    .fetch_optional(&app.pool)
    .await?;
    let Some((id, hash, nombre, placa)) = fila else { return Err(malo()) };
    if !comprobar_pin(e.pin, hash).await {
        return Err(malo());
    }
    let token = hex::encode(rand::random::<[u8; 32]>());
    sqlx::query("update motoristas set intentos = 0, bloqueado_hasta = null where id = $1").bind(id).execute(&app.pool).await?;
    sqlx::query("insert into sesiones (token_hash, motorista_id, vence) values ($1, $2, now() + interval '30 days')")
        .bind(huella(&token))
        .bind(id)
        .execute(&app.pool)
        .await?;
    Ok(Json(json!({ "token": token, "motorista": { "id": id, "nombre": nombre, "placa": placa } })))
}

async fn salir(State(app): State<Ctx>, Sesion(id): Sesion) -> Result<StatusCode, Error> {
    sqlx::query("delete from sesiones where motorista_id = $1").bind(id).execute(&app.pool).await?;
    sqlx::query("update motoristas set conectado = false where id = $1").bind(id).execute(&app.pool).await?;
    app.hub.cerrar(id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Estado {
    conectado: bool,
}
async fn cambiar_estado(State(app): State<Ctx>, Sesion(id): Sesion, Json(e): Json<Estado>) -> Result<StatusCode, Error> {
    sqlx::query("update motoristas set conectado = $2 where id = $1").bind(id).bind(e.conectado).execute(&app.pool).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn solicitudes(app: &Ctx, motorista: i64) -> Result<Vec<Value>, Error> {
    let v: Vec<Viaje> = sqlx::query_as(
        "select v.* from viajes_v v join ofertas o on o.viaje_id = v.id
        where o.motorista_id = $1 and o.respuesta = 'pendiente' and v.estado = 'buscando' and v.ronda_vence > now()",
    )
    .bind(motorista)
    .fetch_all(&app.pool)
    .await?;
    Ok(v.iter().map(viajes::solicitud).collect())
}

/// Todo lo que la app necesita al abrirse o al recuperar la conexión.
async fn situacion(app: &Ctx, id: i64) -> Result<Value, Error> {
    let conectado: bool =
        sqlx::query_scalar("select conectado from motoristas where id = $1").bind(id).fetch_one(&app.pool).await?;
    Ok(json!({ "tipo": "actual", "conectado": conectado, "viaje": viajes::activo_de_motorista(&app.pool, id).await?,
        "solicitudes": solicitudes(app, id).await? }))
}
async fn actual(State(app): State<Ctx>, Sesion(id): Sesion) -> Result<Json<Value>, Error> {
    Ok(Json(situacion(&app, id).await?))
}

/// Id, destino, metros, precio, calificación y hora de un viaje terminado.
type Hecho = (i64, Option<String>, i32, i32, Option<String>, chrono::DateTime<chrono::Utc>);
async fn historial(State(app): State<Ctx>, Sesion(id): Sesion) -> Result<Json<Value>, Error> {
    let filas: Vec<Hecho> = sqlx::query_as(
        "select id, destino_nombre, distancia_m, precio, calificacion, terminado_en from viajes
         where motorista_id = $1 and estado = 'terminado' order by terminado_en desc limit 50",
    )
    .bind(id)
    .fetch_all(&app.pool)
    .await?;
    let (viajes_hoy, total_hoy): (i64, i64) = sqlx::query_as(
        "select count(*), coalesce(sum(precio), 0)::bigint from viajes where motorista_id = $1 and estado = 'terminado'
         and (terminado_en at time zone 'America/Santo_Domingo')::date = (now() at time zone 'America/Santo_Domingo')::date",
    )
    .bind(id)
    .fetch_one(&app.pool)
    .await?;
    let lista: Vec<_> = filas
        .into_iter()
        .map(|(id, destino, metros, precio, nota, en)| {
            json!({
        "id": id, "destino": destino, "distancia_m": metros, "precio": precio, "calificacion": nota, "terminado": en })
        })
        .collect();
    Ok(Json(json!({ "viajes_hoy": viajes_hoy, "total_hoy": total_hoy, "viajes": lista })))
}

async fn accion(
    State(app): State<Ctx>,
    Sesion(m): Sesion,
    Path((id, accion)): Path<(i64, String)>,
) -> Result<Json<Value>, Error> {
    let v = match accion.as_str() {
        "aceptar" => Some(viajes::aceptar(&app, id, m).await?),
        "recoger" => Some(viajes::recoger(&app, id, m).await?),
        "terminar" => Some(viajes::terminar(&app, id, m).await?),
        "rechazar" => {
            viajes::rechazar(&app, id, m).await?;
            None
        }
        "cancelar" => {
            viajes::soltar(&app, id, m).await?;
            None
        }
        _ => return Err(Error::no_existe()),
    };
    Ok(Json(json!({ "viaje": v })))
}

pub async fn ubicar(app: &Ctx, id: i64, p: Punto) -> Result<(), Error> {
    sqlx::query("update motoristas set ubicacion = st_point($2, $3)::geography, ubicacion_en = now() where id = $1")
        .bind(id)
        .bind(p.lon)
        .bind(p.lat)
        .execute(&app.pool)
        .await?;
    Ok(())
}

async fn ws(State(app): State<Ctx>, subida: WebSocketUpgrade) -> Response {
    subida.max_message_size(4096).on_upgrade(move |s| async move {
        if let Err(e) = conversar(app, s).await {
            tracing::debug!("ws: {e}");
        }
    })
}

#[derive(Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
enum DeLaApp {
    Entrar { token: String },
    Ubicacion { lat: f64, lon: f64 },
}

/// El primer mensaje lleva el token, para que no aparezca en la dirección ni en los registros.
async fn conversar(app: Ctx, mut s: WebSocket) -> Result<(), Error> {
    let primero = tokio::time::timeout(Duration::from_secs(10), s.recv()).await.ok().flatten();
    let Some(Ok(Message::Text(t))) = primero else { return Ok(()) };
    let id = match serde_json::from_str(&t) {
        Ok(DeLaApp::Entrar { token }) => motorista_de(&app, &token).await,
        _ => Err(Error::sin_permiso()),
    };
    let Ok(id) = id else {
        let _ = s.send(Message::Text(json!({ "tipo": "sin_permiso" }).to_string().into())).await;
        return Ok(());
    };
    // Se conecta antes de leer la situación, para no perder un aviso entre las dos cosas.
    let mut avisos = app.hub.conectar(id);
    if s.send(Message::Text(situacion(&app, id).await?.to_string().into())).await.is_err() {
        return Ok(());
    }
    loop {
        tokio::select! {
            aviso = avisos.recv() => {
                let Some(a) = aviso else { return Ok(()) };
                if s.send(Message::Text(a.into())).await.is_err() { return Ok(()) }
            }
            m = tokio::time::timeout(Duration::from_secs(90), s.recv()) => match m {
                Ok(Some(Ok(Message::Text(t)))) => {
                    if let Ok(DeLaApp::Ubicacion { lat, lon }) = serde_json::from_str(&t) && let Some(p) = Punto::nuevo(lat, lon) {
                        ubicar(&app, id, p).await?;
                    }
                }
                Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None) | Err(_) => return Ok(()),
                Ok(Some(Ok(_))) => {}
            }
        }
    }
}
