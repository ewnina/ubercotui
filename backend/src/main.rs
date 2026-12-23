use backend::{App, config::Config, db, hub::Hub, rutas, simulador, vigilar_rondas, whatsapp::Whatsapp};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().init();
    let cfg = Config::del_entorno()?;
    let pool = db::conectar(&cfg.database_url).await?;
    let app = Arc::new(App { wa: Whatsapp::nuevo(&cfg), hub: Hub::default(), pool, cfg });

    simulador::preparar(&app).await?;
    tokio::spawn(vigilar_rondas(app.clone()));
    if app.cfg.simulados > 0 {
        tokio::spawn(simulador::correr(app.clone()));
    }

    let oyente = tokio::net::TcpListener::bind(("0.0.0.0", app.cfg.puerto)).await?;
    tracing::info!("escuchando en el puerto {}", app.cfg.puerto);
    axum::serve(oyente, rutas(app)).await?;
    Ok(())
}
