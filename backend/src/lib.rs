pub mod admin;
pub mod bot;
pub mod config;
pub mod db;
pub mod error;
pub mod hub;
pub mod motorista;
pub mod seguimiento;
pub mod simulador;
pub mod viajes;
pub mod whatsapp;

use axum::{Router, extract::State, routing::get};
use std::sync::Arc;
use tower_http::{cors::CorsLayer, limit::RequestBodyLimitLayer};

pub struct App {
    pub pool: sqlx::PgPool,
    pub cfg: config::Config,
    pub wa: whatsapp::Whatsapp,
    pub hub: hub::Hub,
}
pub type Ctx = Arc<App>;

pub fn rutas(app: Ctx) -> Router {
    Router::new()
        .route("/salud", get(salud))
        .merge(whatsapp::rutas())
        .merge(motorista::rutas())
        .merge(seguimiento::rutas())
        .nest("/admin", admin::rutas(app.clone()))
        .layer(CorsLayer::permissive())
        .layer(RequestBodyLimitLayer::new(1024 * 1024))
        .with_state(app)
}

async fn salud(State(app): State<Ctx>) -> Result<&'static str, error::Error> {
    sqlx::query("select 1").execute(&app.pool).await?;
    Ok("ok")
}

/// Revisa cada segundo las rondas vencidas. El vencimiento vive en la base, así sobrevive reinicios.
pub async fn vigilar_rondas(app: Ctx) {
    let mut reloj = tokio::time::interval(std::time::Duration::from_secs(1));
    reloj.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        reloj.tick().await;
        if let Err(e) = viajes::procesar_vencidos(&app).await {
            tracing::error!("rondas: {e}");
        }
    }
}
