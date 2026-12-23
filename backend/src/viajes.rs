//! Reglas del viaje. Cada cambio de estado ocurre en una transacción y los avisos salen después.
use crate::{Ctx, bot, error::Error};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, PgConnection, PgPool};

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Viaje {
    pub id: i64,
    #[serde(skip)]
    pub codigo: String,
    pub pasajero_id: i64,
    pub motorista_id: Option<i64>,
    pub destino_nombre: Option<String>,
    pub distancia_m: i32,
    pub precio: i32,
    pub estado: String,
    pub ronda: i32,
    pub ronda_vence: Option<DateTime<Utc>>,
    pub calificacion: Option<String>,
    pub creado: DateTime<Utc>,
    pub terminado_en: Option<DateTime<Utc>>,
    pub origen_lat: f64,
    pub origen_lon: f64,
    pub destino_lat: f64,
    pub destino_lon: f64,
    pub pasajero_nombre: Option<String>,
    pub pasajero_telefono: Option<String>,
    #[serde(skip)]
    pub pasajero_wa: String,
    pub motorista_nombre: Option<String>,
    pub motorista_placa: Option<String>,
    pub motorista_lat: Option<f64>,
    pub motorista_lon: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Punto {
    pub lat: f64,
    pub lon: f64,
}
impl Punto {
    pub fn nuevo(lat: f64, lon: f64) -> Option<Self> {
        ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some(Self { lat, lon })
    }
}

/// Precio en pesos: base, más cada metro adicional, redondeado hacia arriba a múltiplos de 5.
pub fn precio(metros: i64, base: i64, incluidos: i64, por_km: i64) -> i64 {
    let milesimas = base * 1000 + (metros - incluidos).max(0) * por_km;
    (milesimas + 4999) / 5000 * 5
}

pub async fn obtener(pool: &PgPool, id: i64) -> Result<Viaje, Error> {
    sqlx::query_as("select * from viajes_v where id = $1").bind(id).fetch_optional(pool).await?.ok_or_else(Error::no_existe)
}

pub async fn abierto_de(pool: &PgPool, pasajero: i64) -> Result<Option<Viaje>, Error> {
    Ok(sqlx::query_as(
        "select * from viajes_v where pasajero_id = $1 and estado in ('cotizado','buscando','asignado','en_curso')",
    )
    .bind(pasajero)
    .fetch_optional(pool)
    .await?)
}

pub async fn activo_de_motorista(pool: &PgPool, motorista: i64) -> Result<Option<Viaje>, Error> {
    Ok(sqlx::query_as("select * from viajes_v where motorista_id = $1 and estado in ('asignado','en_curso')")
        .bind(motorista)
        .fetch_optional(pool)
        .await?)
}

async fn evento(c: &mut PgConnection, viaje: i64, estado: &str) -> Result<(), Error> {
    sqlx::query("insert into eventos_viaje (viaje_id, estado) values ($1, $2)").bind(viaje).bind(estado).execute(c).await?;
    Ok(())
}

pub async fn cotizar(app: &Ctx, pasajero: i64, origen: Punto, destino: Punto, nombre: Option<&str>) -> Result<Viaje, Error> {
    let mut tx = app.pool.begin().await?;
    let (base, incluidos, km, metros): (i32, i32, i32, i32) = sqlx::query_as(
        "select tarifa_base, metros_incluidos, precio_km,
           round(st_distance(st_point($1, $2)::geography, st_point($3, $4)::geography) * factor_ruta)::int from ajustes",
    )
    .bind(origen.lon)
    .bind(origen.lat)
    .bind(destino.lon)
    .bind(destino.lat)
    .fetch_one(&mut *tx)
    .await?;
    let total = precio(metros.into(), base.into(), incluidos.into(), km.into()) as i32;
    let codigo = hex::encode(rand::random::<[u8; 16]>());
    let id: i64 = sqlx::query_scalar(
        "insert into viajes (codigo, pasajero_id, origen, destino, destino_nombre, distancia_m, precio)
         values ($1, $2, st_point($3, $4)::geography, st_point($5, $6)::geography, $7, $8, $9)
         on conflict (pasajero_id) where estado in ('cotizado','buscando','asignado','en_curso') do nothing returning id",
    )
    .bind(codigo)
    .bind(pasajero)
    .bind(origen.lon)
    .bind(origen.lat)
    .bind(destino.lon)
    .bind(destino.lat)
    .bind(nombre)
    .bind(metros)
    .bind(total)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::conflicto("Ya hay un viaje abierto"))?;
    sqlx::query("update pasajeros set paso = 'inicio' where id = $1").bind(pasajero).execute(&mut *tx).await?;
    evento(&mut tx, id, "cotizado").await?;
    tx.commit().await?;
    obtener(&app.pool, id).await
}

/// Un precio sin confirmar vale 30 minutos. Después, el pasajero empieza de nuevo.
pub async fn vencer_precio(app: &Ctx, pasajero: i64) -> Result<(), Error> {
    sqlx::query(
        "with v as (update viajes set estado = 'cancelado', terminado_en = now()
          where pasajero_id = $1 and estado = 'cotizado' and creado < now() - interval '30 minutes' returning id)
        insert into eventos_viaje (viaje_id, estado) select id, 'cancelado' from v",
    )
    .bind(pasajero)
    .execute(&app.pool)
    .await?;
    Ok(())
}

enum Ronda {
    Avisados(Vec<i64>),
    Agotada,
}

/// Abre la siguiente ronda con los motoristas libres más cercanos que aún no fueron avisados.
/// Quien llama ya tiene bloqueada la fila del viaje.
async fn abrir_ronda(c: &mut PgConnection, viaje: i64) -> Result<Ronda, Error> {
    let avisados: Vec<i64> = sqlx::query_scalar(
        "with v as (select v.id, v.origen, v.ronda, a.* from viajes v cross join
             (select motoristas_por_ronda, rondas, radio_m from ajustes) a where v.id = $1),
         elegidos as (
           select m.id from motoristas m, v
           where v.ronda < v.rondas and m.activo and m.conectado
             and m.ubicacion_en > now() - interval '60 seconds'
             and st_dwithin(m.ubicacion, v.origen, v.radio_m)
             and not exists (select 1 from viajes o where o.motorista_id = m.id and o.estado in ('asignado','en_curso'))
             and not exists (select 1 from ofertas f where f.viaje_id = v.id and f.motorista_id = m.id)
           -- Las personas van antes que los motoristas simulados del demo.
           order by m.simulado, st_distance(m.ubicacion, v.origen)
           limit (select motoristas_por_ronda from ajustes))
         insert into ofertas (viaje_id, motorista_id, ronda)
         select v.id, e.id, v.ronda + 1 from elegidos e, v returning motorista_id",
    )
    .bind(viaje)
    .fetch_all(&mut *c)
    .await?;
    if avisados.is_empty() {
        sqlx::query("update viajes set estado = 'sin_motorista', ronda_vence = null, terminado_en = now() where id = $1")
            .bind(viaje)
            .execute(&mut *c)
            .await?;
        evento(c, viaje, "sin_motorista").await?;
        return Ok(Ronda::Agotada);
    }
    sqlx::query(
        "update viajes set ronda = ronda + 1,
        ronda_vence = now() + make_interval(secs => (select segundos_ronda from ajustes)) where id = $1",
    )
    .bind(viaje)
    .execute(&mut *c)
    .await?;
    Ok(Ronda::Avisados(avisados))
}

/// Lo que ve un motorista antes de aceptar. No incluye los datos del pasajero.
pub fn solicitud(v: &Viaje) -> Value {
    let segundos = v.ronda_vence.map_or(0, |t| (t - Utc::now()).num_seconds().max(0));
    json!({ "tipo": "solicitud", "viaje_id": v.id, "precio": v.precio, "distancia_m": v.distancia_m,
        "origen": { "lat": v.origen_lat, "lon": v.origen_lon },
        "destino": { "lat": v.destino_lat, "lon": v.destino_lon, "nombre": v.destino_nombre },
        "vence": v.ronda_vence, "segundos": segundos })
}

fn cerrar_solicitud(app: &Ctx, viaje: i64, motoristas: &[i64], motivo: &str) {
    for m in motoristas {
        app.hub.enviar(*m, &json!({ "tipo": "solicitud_cerrada", "viaje_id": viaje, "motivo": motivo }));
    }
}

async fn anunciar(app: &Ctx, viaje: i64, ronda: Ronda) -> Result<(), Error> {
    let v = obtener(&app.pool, viaje).await?;
    match ronda {
        Ronda::Avisados(lista) => {
            let mensaje = solicitud(&v);
            lista.iter().for_each(|m| app.hub.enviar(*m, &mensaje));
        }
        Ronda::Agotada => bot::sin_motorista(app, &v).await,
    }
    Ok(())
}

/// Marca como perdidas las ofertas pendientes y devuelve a quiénes avisar.
async fn perder_pendientes(c: &mut PgConnection, viaje: i64) -> Result<Vec<i64>, Error> {
    Ok(sqlx::query_scalar(
        "update ofertas set respuesta = 'perdida' where viaje_id = $1 and respuesta = 'pendiente' returning motorista_id",
    )
    .bind(viaje)
    .fetch_all(c)
    .await?)
}

pub async fn confirmar(app: &Ctx, viaje: i64, pasajero: i64) -> Result<(), Error> {
    let mut tx = app.pool.begin().await?;
    let filas = sqlx::query("update viajes set estado = 'buscando' where id = $1 and pasajero_id = $2 and estado = 'cotizado'")
        .bind(viaje)
        .bind(pasajero)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if filas == 0 {
        return Err(Error::conflicto("Ese precio ya no está disponible"));
    }
    evento(&mut tx, viaje, "buscando").await?;
    let ronda = abrir_ronda(&mut tx, viaje).await?;
    tx.commit().await?;
    if matches!(ronda, Ronda::Avisados(_)) {
        bot::buscando(app, &obtener(&app.pool, viaje).await?).await;
    }
    anunciar(app, viaje, ronda).await
}

pub async fn procesar_vencidos(app: &Ctx) -> Result<(), Error> {
    loop {
        let mut tx = app.pool.begin().await?;
        let Some(viaje): Option<i64> = sqlx::query_scalar(
            "select id from viajes where estado = 'buscando' and ronda_vence <= now()
             order by ronda_vence limit 1 for update skip locked",
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(());
        };
        let perdieron = perder_pendientes(&mut tx, viaje).await?;
        let ronda = abrir_ronda(&mut tx, viaje).await?;
        tx.commit().await?;
        cerrar_solicitud(app, viaje, &perdieron, "vencida");
        anunciar(app, viaje, ronda).await?;
    }
}

/// Bloquea el viaje y devuelve su estado y motorista actuales.
async fn bloquear(c: &mut PgConnection, viaje: i64) -> Result<(String, Option<i64>), Error> {
    sqlx::query_as("select estado, motorista_id from viajes where id = $1 for update")
        .bind(viaje)
        .fetch_optional(c)
        .await?
        .ok_or_else(Error::no_existe)
}

const TOMADO: &str = "Este viaje ya fue tomado";

/// El bloqueo de la fila hace que, si dos aceptan a la vez, solo el primero gane.
pub async fn aceptar(app: &Ctx, viaje: i64, motorista: i64) -> Result<Viaje, Error> {
    let mut tx = app.pool.begin().await?;
    let (estado, _) = bloquear(&mut tx, viaje).await?;
    if estado != "buscando" {
        return Err(Error::conflicto(TOMADO));
    }
    let valida = sqlx::query(
        "update ofertas o set respuesta = 'aceptada' from viajes v, motoristas m
        where o.viaje_id = $1 and o.motorista_id = $2 and o.respuesta = 'pendiente'
          and v.id = o.viaje_id and v.ronda_vence > now() and m.id = o.motorista_id and m.activo",
    )
    .bind(viaje)
    .bind(motorista)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if valida == 0 {
        return Err(Error::conflicto("La solicitud venció"));
    }
    let r = sqlx::query("update viajes set estado = 'asignado', motorista_id = $2, ronda_vence = null where id = $1")
        .bind(viaje)
        .bind(motorista)
        .execute(&mut *tx)
        .await;
    if let Err(sqlx::Error::Database(e)) = &r
        && e.is_unique_violation()
    {
        return Err(Error::conflicto("Ya tienes un viaje activo"));
    }
    r?;
    let perdieron = perder_pendientes(&mut tx, viaje).await?;
    evento(&mut tx, viaje, "asignado").await?;
    tx.commit().await?;
    cerrar_solicitud(app, viaje, &perdieron, "tomada");
    let v = obtener(&app.pool, viaje).await?;
    bot::asignado(app, &v).await;
    Ok(v)
}

pub async fn rechazar(app: &Ctx, viaje: i64, motorista: i64) -> Result<(), Error> {
    let mut tx = app.pool.begin().await?;
    let (estado, _) = bloquear(&mut tx, viaje).await?;
    let filas = sqlx::query(
        "update ofertas set respuesta = 'rechazada' where viaje_id = $1 and motorista_id = $2 and respuesta = 'pendiente'",
    )
    .bind(viaje)
    .bind(motorista)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if estado != "buscando" || filas == 0 {
        return Ok(());
    }
    // Si ya respondieron todos, no hace falta esperar a que venza la ronda.
    sqlx::query(
        "update viajes set ronda_vence = now() where id = $1
        and not exists (select 1 from ofertas where viaje_id = $1 and respuesta = 'pendiente')",
    )
    .bind(viaje)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    procesar_vencidos(app).await
}

async fn avanzar(app: &Ctx, viaje: i64, motorista: i64, de: &str, a: &str) -> Result<Viaje, Error> {
    let mut tx = app.pool.begin().await?;
    let filas = sqlx::query(
        "update viajes set estado = $4, terminado_en = case when $4 = 'terminado' then now() end
        where id = $1 and motorista_id = $2 and estado = $3",
    )
    .bind(viaje)
    .bind(motorista)
    .bind(de)
    .bind(a)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if filas == 0 {
        return Err(Error::conflicto("El viaje no está en ese paso"));
    }
    evento(&mut tx, viaje, a).await?;
    tx.commit().await?;
    obtener(&app.pool, viaje).await
}

pub async fn recoger(app: &Ctx, viaje: i64, motorista: i64) -> Result<Viaje, Error> {
    avanzar(app, viaje, motorista, "asignado", "en_curso").await
}

pub async fn terminar(app: &Ctx, viaje: i64, motorista: i64) -> Result<Viaje, Error> {
    let v = avanzar(app, viaje, motorista, "en_curso", "terminado").await?;
    bot::terminado(app, &v).await;
    Ok(v)
}

/// El motorista desiste antes de recoger: se busca otro desde cero, sin volver a avisarle a él.
pub async fn soltar(app: &Ctx, viaje: i64, motorista: i64) -> Result<(), Error> {
    let mut tx = app.pool.begin().await?;
    let (estado, asignado) = bloquear(&mut tx, viaje).await?;
    if estado != "asignado" || asignado != Some(motorista) {
        return Err(Error::conflicto("Ya no se puede cancelar este viaje"));
    }
    sqlx::query("update ofertas set respuesta = 'cancelada' where viaje_id = $1 and motorista_id = $2")
        .bind(viaje)
        .bind(motorista)
        .execute(&mut *tx)
        .await?;
    sqlx::query("delete from ofertas where viaje_id = $1 and respuesta <> 'cancelada'").bind(viaje).execute(&mut *tx).await?;
    sqlx::query("update viajes set estado = 'buscando', motorista_id = null, ronda = 0 where id = $1")
        .bind(viaje)
        .execute(&mut *tx)
        .await?;
    evento(&mut tx, viaje, "buscando").await?;
    let ronda = abrir_ronda(&mut tx, viaje).await?;
    tx.commit().await?;
    if matches!(ronda, Ronda::Avisados(_)) {
        bot::buscando_otro(app, &obtener(&app.pool, viaje).await?).await;
    }
    anunciar(app, viaje, ronda).await
}

pub enum Quien {
    Pasajero(i64),
    Admin,
}

pub async fn cancelar(app: &Ctx, viaje: i64, quien: Quien) -> Result<(), Error> {
    let mut tx = app.pool.begin().await?;
    let (estado, motorista) = bloquear(&mut tx, viaje).await?;
    let permitido = match quien {
        Quien::Pasajero(p) => {
            let suyo: bool = sqlx::query_scalar("select pasajero_id = $2 from viajes where id = $1")
                .bind(viaje)
                .bind(p)
                .fetch_one(&mut *tx)
                .await?;
            suyo && matches!(estado.as_str(), "cotizado" | "buscando" | "asignado")
        }
        Quien::Admin => matches!(estado.as_str(), "cotizado" | "buscando" | "asignado" | "en_curso"),
    };
    if !permitido {
        return Err(Error::conflicto("Ya no se puede cancelar este viaje"));
    }
    let pendientes = perder_pendientes(&mut tx, viaje).await?;
    sqlx::query("update viajes set estado = 'cancelado', ronda_vence = null, terminado_en = now() where id = $1")
        .bind(viaje)
        .execute(&mut *tx)
        .await?;
    evento(&mut tx, viaje, "cancelado").await?;
    tx.commit().await?;
    cerrar_solicitud(app, viaje, &pendientes, "cancelada");
    if let Some(m) = motorista {
        app.hub.enviar(m, &json!({ "tipo": "viaje_cancelado", "viaje_id": viaje }));
    }
    let v = obtener(&app.pool, viaje).await?;
    bot::cancelado(app, &v).await;
    Ok(())
}

pub async fn calificar(app: &Ctx, viaje: i64, pasajero: i64, nota: &str) -> Result<bool, Error> {
    Ok(sqlx::query("update viajes set calificacion = $3 where id = $1 and pasajero_id = $2 and estado = 'terminado' and calificacion is null")
        .bind(viaje).bind(pasajero).bind(nota).execute(&app.pool).await?.rows_affected() == 1)
}

#[cfg(test)]
mod tests {
    use super::precio;
    #[test]
    fn precios_del_documento() {
        for (metros, esperado) in [(0, 50), (800, 50), (1000, 50), (1001, 55), (2400, 85), (5000, 150)] {
            assert_eq!(precio(metros, 50, 1000, 25), esperado, "{metros} m");
        }
    }
}
