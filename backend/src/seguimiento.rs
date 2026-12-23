//! Datos del mapa que ve el pasajero. El código es secreto y deja de servir al terminar.
use crate::{Ctx, error::Error, viajes::Viaje};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use serde_json::{Value, json};

pub fn rutas() -> Router<Ctx> {
    Router::new().route("/seguimiento/{codigo}", get(ver))
}

async fn ver(State(app): State<Ctx>, Path(codigo): Path<String>) -> Result<Json<Value>, Error> {
    let v: Viaje = sqlx::query_as("select * from viajes_v where codigo = $1 and estado in ('buscando','asignado','en_curso')")
        .bind(codigo)
        .fetch_optional(&app.pool)
        .await?
        .ok_or_else(Error::no_existe)?;
    let motorista = v.motorista_id.map(|_| {
        json!({ "nombre": v.motorista_nombre, "placa": v.motorista_placa,
        "lat": v.motorista_lat, "lon": v.motorista_lon })
    });
    Ok(Json(json!({ "estado": v.estado, "precio": v.precio, "motorista": motorista,
        "origen": { "lat": v.origen_lat, "lon": v.origen_lon },
        "destino": { "lat": v.destino_lat, "lon": v.destino_lon, "nombre": v.destino_nombre } })))
}
