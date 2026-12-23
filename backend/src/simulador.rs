//! Motoristas simulados para presentar el demo sin ayuda. Se mueven más rápido que uno real.
use crate::{Ctx, error::Error, viajes};
use std::time::Duration;

const NOMBRES: [&str; 6] = ["Juan", "Pedro", "Luis", "Carlos", "Rafael", "Miguel"];
const PASO_M: f64 = 50.0;

pub async fn preparar(app: &Ctx) -> Result<(), Error> {
    for i in 0..app.cfg.simulados {
        let angulo = i as f64 * 2.4;
        let metros = 300.0 + 250.0 * i as f64;
        sqlx::query("insert into motoristas (nombre, telefono, placa, pin_hash, simulado, ubicacion)
            values ($1, $2, $3, 'x', true, st_project(st_point(-70.1494, 19.0528)::geography, $4, $5)) on conflict (telefono) do nothing")
            .bind(format!("{} (simulado)", NOMBRES[i as usize % NOMBRES.len()])).bind(format!("simulado-{i}"))
            .bind(format!("DEMO-{:02}", i + 1)).bind(metros).bind(angulo).execute(&app.pool).await?;
    }
    sqlx::query("update motoristas set conectado = telefono in (select 'simulado-' || n from generate_series(0, $1 - 1) n) where simulado")
        .bind(app.cfg.simulados).execute(&app.pool).await?;
    Ok(())
}

pub async fn correr(app: Ctx) {
    let mut reloj = tokio::time::interval(Duration::from_secs(2));
    reloj.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        reloj.tick().await;
        if let Err(e) = paso(&app, 8).await {
            tracing::error!("simulador: {e}");
        }
    }
}

/// Un paso: acepta lo pendiente tras `espera` segundos y mueve a quienes tienen viaje.
pub async fn paso(app: &Ctx, espera: i32) -> Result<(), Error> {
    sqlx::query("update motoristas set ubicacion_en = now() where simulado and conectado").execute(&app.pool).await?;
    let ofertas: Vec<(i64, i64)> = sqlx::query_as(
        "select o.viaje_id, o.motorista_id from ofertas o join motoristas m on m.id = o.motorista_id
        where m.simulado and o.respuesta = 'pendiente' and o.creado <= now() - make_interval(secs => $1) order by random()",
    )
    .bind(espera)
    .fetch_all(&app.pool)
    .await?;
    for (viaje, motorista) in ofertas {
        match viajes::aceptar(app, viaje, motorista).await {
            Ok(_) | Err(Error::Http(..)) => {}
            Err(e) => return Err(e),
        }
    }
    let activos: Vec<(i64, i64, String, f64)> = sqlx::query_as(
        "select v.id, m.id, v.estado, st_distance(m.ubicacion, case v.estado when 'asignado' then v.origen else v.destino end)
         from viajes v join motoristas m on m.id = v.motorista_id where m.simulado and v.estado in ('asignado','en_curso')",
    )
    .fetch_all(&app.pool)
    .await?;
    for (viaje, motorista, estado, falta) in activos {
        if falta < 1.0 {
            let r = if estado == "asignado" {
                viajes::recoger(app, viaje, motorista).await
            } else {
                viajes::terminar(app, viaje, motorista).await
            };
            if let Err(e) = r
                && !matches!(e, Error::Http(..))
            {
                return Err(e);
            }
            continue;
        }
        sqlx::query("update motoristas m set ubicacion = case when $3 <= $4 then t.p
              else st_project(m.ubicacion, $4, st_azimuth(m.ubicacion, t.p)) end
            from (select case estado when 'asignado' then origen else destino end as p from viajes where id = $1) t where m.id = $2")
            .bind(viaje).bind(motorista).bind(falta).bind(PASO_M).execute(&app.pool).await?;
    }
    Ok(())
}
