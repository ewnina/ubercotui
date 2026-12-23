//! API del panel web. Toda la sección pide la contraseña del administrador.
use crate::{
    Ctx,
    error::Error,
    motorista::{cifrar_pin, pin_valido},
    viajes::{self, Punto, Quien, Viaje},
};
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::{delete, get, patch, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::FromRow;
use subtle::ConstantTimeEq;

pub fn rutas(app: Ctx) -> Router<Ctx> {
    Router::new()
        .route("/viajes", get(listar_viajes))
        .route("/viajes/{id}/cancelar", post(cancelar))
        .route("/motoristas", get(listar_motoristas).post(crear_motorista))
        .route("/motoristas/{id}", patch(editar_motorista))
        .route("/ajustes", get(ver_ajustes).put(guardar_ajustes))
        .route("/lugares", get(listar_lugares).post(crear_lugar))
        .route("/lugares/{id}", delete(borrar_lugar))
        .route_layer(middleware::from_fn_with_state(app, exigir_clave))
}

async fn exigir_clave(State(app): State<Ctx>, req: Request, sigue: Next) -> Result<Response, Error> {
    let dada =
        req.headers().get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
    let igual = Sha256::digest(dada.as_bytes()).ct_eq(&Sha256::digest(app.cfg.admin_clave.as_bytes()));
    if !bool::from(igual) {
        return Err(Error::sin_permiso());
    }
    Ok(sigue.run(req).await)
}

async fn listar_viajes(State(app): State<Ctx>) -> Result<Json<Vec<Viaje>>, Error> {
    Ok(Json(sqlx::query_as("select * from viajes_v order by id desc limit 100").fetch_all(&app.pool).await?))
}
async fn cancelar(State(app): State<Ctx>, Path(id): Path<i64>) -> Result<StatusCode, Error> {
    viajes::cancelar(&app, id, Quien::Admin).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(FromRow, Serialize)]
struct Motorista {
    id: i64,
    nombre: String,
    telefono: String,
    placa: String,
    activo: bool,
    conectado: bool,
    simulado: bool,
    en_linea: bool,
    lat: Option<f64>,
    lon: Option<f64>,
}
async fn listar_motoristas(State(app): State<Ctx>) -> Result<Json<Vec<Motorista>>, Error> {
    Ok(Json(
        sqlx::query_as(
            "select id, nombre, telefono, placa, activo, conectado, simulado,
        activo and conectado and coalesce(ubicacion_en > now() - interval '60 seconds', false) as en_linea,
        st_y(ubicacion::geometry) as lat, st_x(ubicacion::geometry) as lon from motoristas order by nombre, id",
        )
        .fetch_all(&app.pool)
        .await?,
    ))
}

#[derive(Deserialize)]
struct NuevoMotorista {
    nombre: String,
    telefono: String,
    placa: String,
    pin: String,
}
async fn crear_motorista(State(app): State<Ctx>, Json(m): Json<NuevoMotorista>) -> Result<(StatusCode, Json<Value>), Error> {
    if [&m.nombre, &m.telefono, &m.placa].iter().any(|c| c.trim().is_empty() || c.len() > 80) {
        return Err(Error::invalido("Faltan el nombre, el teléfono o la placa"));
    }
    if !pin_valido(&m.pin) {
        return Err(Error::invalido("El PIN debe tener de 4 a 8 números"));
    }
    let hash = cifrar_pin(m.pin).await?;
    let id: i64 = sqlx::query_scalar(
        "insert into motoristas (nombre, telefono, placa, pin_hash) values ($1, $2, $3, $4)
        on conflict (telefono) do nothing returning id",
    )
    .bind(m.nombre.trim())
    .bind(m.telefono.trim())
    .bind(m.placa.trim())
    .bind(hash)
    .fetch_optional(&app.pool)
    .await?
    .ok_or(Error::conflicto("Ese teléfono ya está registrado"))?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

#[derive(Deserialize)]
struct Cambios {
    activo: Option<bool>,
    pin: Option<String>,
}
async fn editar_motorista(State(app): State<Ctx>, Path(id): Path<i64>, Json(c): Json<Cambios>) -> Result<StatusCode, Error> {
    if c.pin.as_deref().is_some_and(|p| !pin_valido(p)) {
        return Err(Error::invalido("El PIN debe tener de 4 a 8 números"));
    }
    let cierra = c.activo == Some(false) || c.pin.is_some();
    let hash = match c.pin {
        Some(p) => Some(cifrar_pin(p).await?),
        None => None,
    };
    let filas = sqlx::query(
        "update motoristas set activo = coalesce($2, activo), pin_hash = coalesce($3, pin_hash),
        conectado = conectado and coalesce($2, true),
        intentos = case when $3::text is null then intentos else 0 end,
        bloqueado_hasta = case when $3::text is null then bloqueado_hasta end where id = $1",
    )
    .bind(id)
    .bind(c.activo)
    .bind(hash)
    .execute(&app.pool)
    .await?
    .rows_affected();
    if filas == 0 {
        return Err(Error::no_existe());
    }
    if cierra {
        sqlx::query("delete from sesiones where motorista_id = $1").bind(id).execute(&app.pool).await?;
        app.hub.cerrar(id);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(FromRow, Serialize, Deserialize)]
struct Ajustes {
    tarifa_base: i32,
    metros_incluidos: i32,
    precio_km: i32,
    factor_ruta: f64,
    segundos_ronda: i32,
    motoristas_por_ronda: i32,
    rondas: i32,
    radio_m: i32,
}
async fn ver_ajustes(State(app): State<Ctx>) -> Result<Json<Ajustes>, Error> {
    Ok(Json(sqlx::query_as("select * from ajustes").fetch_one(&app.pool).await?))
}
async fn guardar_ajustes(State(app): State<Ctx>, Json(a): Json<Ajustes>) -> Result<StatusCode, Error> {
    let r = sqlx::query(
        "update ajustes set tarifa_base = $1, metros_incluidos = $2, precio_km = $3, factor_ruta = $4,
        segundos_ronda = $5, motoristas_por_ronda = $6, rondas = $7, radio_m = $8",
    )
    .bind(a.tarifa_base)
    .bind(a.metros_incluidos)
    .bind(a.precio_km)
    .bind(a.factor_ruta)
    .bind(a.segundos_ronda)
    .bind(a.motoristas_por_ronda)
    .bind(a.rondas)
    .bind(a.radio_m)
    .execute(&app.pool)
    .await;
    match r {
        Err(sqlx::Error::Database(e)) if e.is_check_violation() => Err(Error::invalido("Algún valor está fuera de rango")),
        r => {
            r?;
            Ok(StatusCode::NO_CONTENT)
        }
    }
}

async fn listar_lugares(State(app): State<Ctx>) -> Result<Json<Vec<Value>>, Error> {
    let f: Vec<(i64, String, f64, f64)> =
        sqlx::query_as("select id, nombre, st_y(ubicacion::geometry), st_x(ubicacion::geometry) from lugares order by orden, id")
            .fetch_all(&app.pool)
            .await?;
    Ok(Json(f.into_iter().map(|(id, nombre, lat, lon)| json!({ "id": id, "nombre": nombre, "lat": lat, "lon": lon })).collect()))
}
#[derive(Deserialize)]
struct NuevoLugar {
    nombre: String,
    lat: f64,
    lon: f64,
}
async fn crear_lugar(State(app): State<Ctx>, Json(l): Json<NuevoLugar>) -> Result<(StatusCode, Json<Value>), Error> {
    let p = Punto::nuevo(l.lat, l.lon).ok_or(Error::invalido("Ubicación no válida"))?;
    let nombre = l.nombre.trim();
    if nombre.is_empty() || nombre.chars().count() > 24 {
        return Err(Error::invalido("El nombre debe tener de 1 a 24 letras"));
    }
    let id: i64 = sqlx::query_scalar(
        "insert into lugares (nombre, ubicacion, orden)
        select $1, st_point($2, $3)::geography, coalesce(max(orden), 0) + 1 from lugares having count(*) < 10 returning id",
    )
    .bind(nombre)
    .bind(p.lon)
    .bind(p.lat)
    .fetch_optional(&app.pool)
    .await?
    .ok_or(Error::conflicto("WhatsApp permite 10 lugares como máximo"))?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}
async fn borrar_lugar(State(app): State<Ctx>, Path(id): Path<i64>) -> Result<StatusCode, Error> {
    sqlx::query("delete from lugares where id = $1").bind(id).execute(&app.pool).await?;
    Ok(StatusCode::NO_CONTENT)
}
