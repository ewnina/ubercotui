//! Conversación con el pasajero.
use crate::{
    Ctx,
    error::Error,
    viajes::{self, Punto, Quien, Viaje},
    whatsapp::{Destino, Entrada, Mensaje, botones, lista, pedir_ubicacion, texto},
};
use serde_json::Value;
use sqlx::FromRow;

#[derive(FromRow)]
struct Pasajero {
    id: i64,
    wa_usuario: String,
    telefono: Option<String>,
    paso: String,
    origen_lat: Option<f64>,
    origen_lon: Option<f64>,
}

const DONDE: &str = "¿Dónde te recogemos? Toca el botón para enviar tu ubicación.";

async fn decir(app: &Ctx, p: &Pasajero, contenido: Value) {
    app.wa.enviar(&Destino { wa_usuario: &p.wa_usuario, telefono: p.telefono.as_deref() }, contenido).await;
}
async fn avisar(app: &Ctx, v: &Viaje, contenido: Value) {
    app.wa.enviar(&Destino { wa_usuario: &v.pasajero_wa, telefono: v.pasajero_telefono.as_deref() }, contenido).await;
}
fn boton_cancelar(v: &Viaje) -> (String, &'static str) {
    (format!("cancelar:{}", v.id), "Cancelar")
}
fn boton_pedir(titulo: &'static str) -> (String, &'static str) {
    ("pedir".into(), titulo)
}

async fn registrar(app: &Ctx, m: &Mensaje) -> Result<Pasajero, Error> {
    // Reconoce al pasajero por cualquiera de sus dos identificadores.
    let mut tx = app.pool.begin().await?;
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))").bind(&m.wa_usuario).execute(&mut *tx).await?;
    let existente: Option<i64> = sqlx::query_scalar(
        "select id from pasajeros where wa_usuario = $1 or telefono = $2 order by (wa_usuario = $1) desc limit 1",
    )
    .bind(&m.wa_usuario)
    .bind(&m.telefono)
    .fetch_optional(&mut *tx)
    .await?;
    let id: i64 = match existente {
        Some(id) => {
            // Si el número pasó a otra cuenta, deja de pertenecer a la anterior.
            sqlx::query("update pasajeros set telefono = null where telefono = $1 and id <> $2")
                .bind(&m.telefono)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("update pasajeros set wa_usuario = $2, telefono = coalesce($3, telefono), nombre = coalesce($4, nombre) where id = $1")
                .bind(id).bind(&m.wa_usuario).bind(&m.telefono).bind(&m.nombre).execute(&mut *tx).await?;
            id
        }
        None => {
            sqlx::query_scalar("insert into pasajeros (wa_usuario, telefono, nombre) values ($1, $2, $3) returning id")
                .bind(&m.wa_usuario)
                .bind(&m.telefono)
                .bind(&m.nombre)
                .fetch_one(&mut *tx)
                .await?
        }
    };
    let p = sqlx::query_as(
        "select id, wa_usuario, telefono, paso, st_y(origen::geometry) as origen_lat,
        st_x(origen::geometry) as origen_lon from pasajeros where id = $1",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(p)
}

async fn empezar(app: &Ctx, p: &Pasajero) -> Result<(), Error> {
    sqlx::query("update pasajeros set paso = 'origen', origen = null where id = $1").bind(p.id).execute(&app.pool).await?;
    decir(app, p, pedir_ubicacion(&format!("¡Hola! {DONDE}"))).await;
    Ok(())
}

async fn pedir_destino(app: &Ctx, p: &Pasajero) -> Result<(), Error> {
    let lugares: Vec<(i64, String)> =
        sqlx::query_as("select id, nombre from lugares order by orden, id limit 10").fetch_all(&app.pool).await?;
    if lugares.is_empty() {
        decir(app, p, pedir_ubicacion("¿A dónde vas? Envía la ubicación de tu destino.")).await;
        return Ok(());
    }
    let filas: Vec<_> = lugares.into_iter().map(|(id, n)| (format!("lugar:{id}"), n)).collect();
    let cuerpo = "¿A dónde vas? Elige un lugar o envía la ubicación de tu destino con el clip 📎.";
    decir(app, p, lista(cuerpo, "Ver lugares", &filas)).await;
    Ok(())
}

async fn cotizar(app: &Ctx, p: &Pasajero, destino: Punto, nombre: Option<&str>) -> Result<(), Error> {
    let (Some(lat), Some(lon)) = (p.origen_lat, p.origen_lon) else { return empezar(app, p).await };
    let v = viajes::cotizar(app, p.id, Punto { lat, lon }, destino, nombre).await?;
    mostrar_precio(app, p, &v).await;
    Ok(())
}
async fn mostrar_precio(app: &Ctx, p: &Pasajero, v: &Viaje) {
    let hacia = v.destino_nombre.as_ref().map(|n| format!(" a {n}")).unwrap_or_default();
    decir(
        app,
        p,
        botones(
            &format!("Tu viaje{hacia} cuesta RD${}, en efectivo. ¿Lo pedimos?", v.precio),
            &[(format!("confirmar:{}", v.id), "Pedir motor"), boton_cancelar(v)],
        ),
    )
    .await;
}

pub async fn atender(app: &Ctx, m: Mensaje) -> Result<(), Error> {
    let p = registrar(app, &m).await?;
    viajes::vencer_precio(app, p.id).await?;
    if let Entrada::Boton(b) = &m.entrada {
        return atender_boton(app, &p, b).await;
    }
    if let Some(v) = viajes::abierto_de(&app.pool, p.id).await? {
        return estado_actual(app, &p, &v, &m.entrada).await;
    }
    match (p.paso.as_str(), m.entrada) {
        (_, Entrada::Texto(t)) if t.trim().eq_ignore_ascii_case("cancelar") => {
            sqlx::query("update pasajeros set paso = 'inicio' where id = $1").bind(p.id).execute(&app.pool).await?;
            decir(app, &p, botones("Listo, no pedimos nada.", &[boton_pedir("Pedir motor")])).await;
        }
        ("destino", Entrada::Ubicacion(punto, nombre)) => cotizar(app, &p, punto, nombre.as_deref()).await?,
        (_, Entrada::Ubicacion(punto, _)) => {
            sqlx::query("update pasajeros set paso = 'destino', origen = st_point($2, $3)::geography where id = $1")
                .bind(p.id)
                .bind(punto.lon)
                .bind(punto.lat)
                .execute(&app.pool)
                .await?;
            pedir_destino(app, &p).await?;
        }
        ("origen", _) => decir(app, &p, pedir_ubicacion(DONDE)).await,
        ("destino", _) => pedir_destino(app, &p).await?,
        (_, Entrada::Texto(t)) if quiere_motor(&t) => empezar(app, &p).await?,
        _ => decir(app, &p, botones("No te entendí. ¿Quieres pedir un motor?", &[boton_pedir("Pedir motor")])).await,
    }
    Ok(())
}

fn quiere_motor(t: &str) -> bool {
    let t = t.to_lowercase();
    t.split(|c: char| !c.is_alphanumeric())
        .any(|w| matches!(w, "motor" | "motoconcho" | "viaje" | "hola" | "buenas" | "buenos" | "saludos" | "klk"))
}

async fn atender_boton(app: &Ctx, p: &Pasajero, boton: &str) -> Result<(), Error> {
    let mut partes = boton.split(':');
    let accion = partes.next().unwrap_or("");
    let id: i64 = partes.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let abierto = viajes::abierto_de(&app.pool, p.id).await?;
    match accion {
        "pedir" => match abierto {
            Some(v) => estado_actual(app, p, &v, &Entrada::Otro).await?,
            None => empezar(app, p).await?,
        },
        "lugar" if abierto.is_none() && p.paso == "destino" => {
            let lugar: Option<(String, f64, f64)> =
                sqlx::query_as("select nombre, st_y(ubicacion::geometry), st_x(ubicacion::geometry) from lugares where id = $1")
                    .bind(id)
                    .fetch_optional(&app.pool)
                    .await?;
            match lugar {
                Some((nombre, lat, lon)) => cotizar(app, p, Punto { lat, lon }, Some(&nombre)).await?,
                None => pedir_destino(app, p).await?,
            }
        }
        "confirmar" => ignorar_conflicto(app, p, viajes::confirmar(app, id, p.id).await).await?,
        "cancelar" => ignorar_conflicto(app, p, viajes::cancelar(app, id, Quien::Pasajero(p.id)).await).await?,
        "calificar" => {
            let nota = partes.next().unwrap_or("");
            if matches!(nota, "bueno" | "regular" | "malo") && viajes::calificar(app, id, p.id, nota).await? {
                decir(app, p, texto("¡Gracias! Tu opinión nos ayuda a mejorar.")).await;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Un botón viejo no es un error: se le explica al pasajero cómo está su viaje.
async fn ignorar_conflicto(app: &Ctx, p: &Pasajero, r: Result<(), Error>) -> Result<(), Error> {
    match r {
        Err(Error::Http(..)) => match viajes::abierto_de(&app.pool, p.id).await? {
            Some(v) => estado_actual(app, p, &v, &Entrada::Otro).await,
            None => {
                decir(app, p, botones("Ese botón ya no está activo. ¿Quieres pedir otro motor?", &[boton_pedir("Pedir motor")]))
                    .await;
                Ok(())
            }
        },
        otro => otro,
    }
}

async fn estado_actual(app: &Ctx, p: &Pasajero, v: &Viaje, entrada: &Entrada) -> Result<(), Error> {
    if let Entrada::Texto(t) = entrada
        && t.trim().eq_ignore_ascii_case("cancelar")
        && v.estado != "en_curso"
    {
        return viajes::cancelar(app, v.id, Quien::Pasajero(p.id)).await;
    }
    match v.estado.as_str() {
        "cotizado" => mostrar_precio(app, p, v).await,
        "buscando" => buscando(app, v).await,
        "asignado" => asignado(app, v).await,
        _ => decir(app, p, texto("Tu viaje está en curso. Te escribimos al llegar.")).await,
    }
    Ok(())
}

pub async fn buscando(app: &Ctx, v: &Viaje) {
    avisar(app, v, botones("Buscando un motor cerca de ti.", &[boton_cancelar(v)])).await;
}
pub async fn buscando_otro(app: &Ctx, v: &Viaje) {
    avisar(app, v, botones("El motorista no puede llegar. Ya buscamos otro cerca de ti.", &[boton_cancelar(v)])).await;
}
pub async fn asignado(app: &Ctx, v: &Viaje) {
    let cuerpo = format!(
        "{} va por ti. Placa {}.\nMíralo aquí: {}/v/{}",
        v.motorista_nombre.as_deref().unwrap_or("Un motorista"),
        v.motorista_placa.as_deref().unwrap_or("-"),
        app.cfg.url_publica,
        v.codigo
    );
    avisar(app, v, botones(&cuerpo, &[boton_cancelar(v)])).await;
}
pub async fn terminado(app: &Ctx, v: &Viaje) {
    let cuerpo = format!(
        "Llegaste. Paga RD${} en efectivo a {}. ¿Cómo estuvo el viaje?",
        v.precio,
        v.motorista_nombre.as_deref().unwrap_or("tu motorista")
    );
    let nota = |n: &str| format!("calificar:{}:{n}", v.id);
    avisar(app, v, botones(&cuerpo, &[(nota("bueno"), "Bueno"), (nota("regular"), "Regular"), (nota("malo"), "Malo")])).await;
}
pub async fn sin_motorista(app: &Ctx, v: &Viaje) {
    avisar(app, v, botones("No hay motores disponibles ahora. Intenta en unos minutos.", &[boton_pedir("Intentar otra vez")]))
        .await;
}
pub async fn cancelado(app: &Ctx, v: &Viaje) {
    avisar(app, v, botones("Tu viaje fue cancelado.", &[boton_pedir("Pedir otro motor")])).await;
}
