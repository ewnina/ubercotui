//! Entrada (webhook) y salida de mensajes con la API oficial de WhatsApp.
use crate::{Ctx, bot, config::Config, error::Error, viajes::Punto};
use axum::{
    Router,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{collections::HashMap, sync::Mutex, time::Duration};

pub enum Whatsapp {
    Real {
        http: reqwest::Client,
        url: String,
        token: String,
    },
    /// Guarda los mensajes en memoria y los escribe en el registro.
    Simulado(Mutex<Vec<(String, Value)>>),
}

impl Whatsapp {
    pub fn nuevo(cfg: &Config) -> Self {
        match &cfg.wa {
            Some(c) => Self::Real {
                http: reqwest::Client::builder().timeout(Duration::from_secs(10)).build().expect("cliente http"),
                url: format!("https://graph.facebook.com/{}/{}/messages", c.version, c.numero_id),
                token: c.token.clone(),
            },
            None => Self::Simulado(Mutex::default()),
        }
    }

    /// Un fallo al enviar se registra y no detiene el viaje.
    pub async fn enviar(&self, destino: &Destino<'_>, mut contenido: Value) {
        match self {
            Self::Simulado(m) => {
                tracing::info!("[WhatsApp simulado] {contenido}");
                let mut m = m.lock().unwrap();
                if m.len() >= 500 {
                    m.remove(0);
                }
                m.push((destino.wa_usuario.to_string(), contenido));
            }
            Self::Real { http, url, token } => {
                contenido["messaging_product"] = json!("whatsapp");
                contenido["recipient_type"] = json!("individual");
                match destino.telefono {
                    Some(t) => contenido["to"] = json!(t),
                    None => contenido["recipient"] = json!(destino.wa_usuario),
                }
                match http.post(url).bearer_auth(token).json(&contenido).send().await {
                    Ok(r) if r.status().is_success() => {}
                    Ok(r) => {
                        let estado = r.status();
                        tracing::error!("WhatsApp respondió {estado}: {}", r.text().await.unwrap_or_default());
                    }
                    Err(e) => tracing::error!("WhatsApp no respondió: {}", e.without_url()),
                }
            }
        }
    }
}

pub struct Destino<'a> {
    pub wa_usuario: &'a str,
    pub telefono: Option<&'a str>,
}

pub fn texto(cuerpo: &str) -> Value {
    json!({ "type": "text", "text": { "body": cuerpo } })
}
/// WhatsApp permite 3 botones como máximo, con títulos de hasta 20 caracteres.
pub fn botones(cuerpo: &str, lista: &[(String, &str)]) -> Value {
    let b: Vec<_> = lista.iter().map(|(id, t)| json!({ "type": "reply", "reply": { "id": id, "title": t } })).collect();
    json!({ "type": "interactive", "interactive": { "type": "button", "body": { "text": cuerpo }, "action": { "buttons": b } } })
}
pub fn pedir_ubicacion(cuerpo: &str) -> Value {
    json!({ "type": "interactive", "interactive": { "type": "location_request_message",
        "body": { "text": cuerpo }, "action": { "name": "send_location" } } })
}
/// WhatsApp permite 10 filas como máximo, con títulos de hasta 24 caracteres.
pub fn lista(cuerpo: &str, boton: &str, filas: &[(String, String)]) -> Value {
    let f: Vec<_> =
        filas.iter().take(10).map(|(id, t)| json!({ "id": id, "title": t.chars().take(24).collect::<String>() })).collect();
    json!({ "type": "interactive", "interactive": { "type": "list", "body": { "text": cuerpo },
        "action": { "button": boton, "sections": [{ "title": "Lugares", "rows": f }] } } })
}

pub enum Entrada {
    Texto(String),
    Boton(String),
    Ubicacion(Punto, Option<String>),
    Otro,
}
pub struct Mensaje {
    pub id: String,
    pub wa_usuario: String,
    pub telefono: Option<String>,
    pub nombre: Option<String>,
    pub entrada: Entrada,
}

pub fn leer_mensajes(cuerpo: &Value) -> Vec<Mensaje> {
    let lista = |v: &Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
    let cadena = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(String::from);
    let mut salida = vec![];
    for cambio in lista(cuerpo, "entry").iter().flat_map(|e| lista(e, "changes")) {
        let valor = &cambio["value"];
        for m in lista(valor, "messages") {
            // Desde 2026 el teléfono puede faltar; el identificador de usuario llega siempre.
            let telefono = cadena(&m["from"]);
            let usuario = cadena(&m["from_user_id"]).or_else(|| telefono.clone());
            let (Some(id), Some(wa_usuario)) = (cadena(&m["id"]), usuario) else { continue };
            let nombre = lista(valor, "contacts")
                .iter()
                .find(|c| c["user_id"] == m["from_user_id"] && c["wa_id"] == m["from"])
                .and_then(|c| cadena(&c["profile"]["name"]));
            let entrada = match m["type"].as_str() {
                Some("text") => Entrada::Texto(m["text"]["body"].as_str().unwrap_or("").to_string()),
                Some("location") => {
                    let l = &m["location"];
                    match (l["latitude"].as_f64(), l["longitude"].as_f64()) {
                        (Some(lat), Some(lon)) => {
                            Punto::nuevo(lat, lon).map_or(Entrada::Otro, |p| Entrada::Ubicacion(p, cadena(&l["name"])))
                        }
                        _ => Entrada::Otro,
                    }
                }
                Some("interactive") => {
                    let i = &m["interactive"];
                    cadena(&i["button_reply"]["id"])
                        .or_else(|| cadena(&i["list_reply"]["id"]))
                        .map_or(Entrada::Otro, Entrada::Boton)
                }
                _ => Entrada::Otro,
            };
            salida.push(Mensaje { id, wa_usuario, telefono, nombre, entrada });
        }
    }
    salida
}

pub fn rutas() -> Router<Ctx> {
    Router::new().route("/whatsapp/webhook", get(verificar).post(recibir))
}

async fn verificar(State(app): State<Ctx>, Query(q): Query<HashMap<String, String>>) -> Result<String, Error> {
    let v = |k: &str| q.get(k).map(String::as_str).unwrap_or("");
    if v("hub.mode") == "subscribe" && v("hub.verify_token") == app.cfg.wa_verificacion {
        return Ok(v("hub.challenge").to_string());
    }
    Err(Error::Http(StatusCode::FORBIDDEN, "Verificación incorrecta"))
}

pub fn firma_valida(secreto: &str, cuerpo: &[u8], cabecera: Option<&str>) -> bool {
    let Some(firma) = cabecera.and_then(|c| c.strip_prefix("sha256=")).and_then(|h| hex::decode(h).ok()) else { return false };
    let mut mac = Hmac::<Sha256>::new_from_slice(secreto.as_bytes()).expect("cualquier largo sirve");
    mac.update(cuerpo);
    mac.verify_slice(&firma).is_ok()
}

async fn recibir(State(app): State<Ctx>, h: HeaderMap, cuerpo: Bytes) -> Result<StatusCode, Error> {
    let firma = h.get("x-hub-signature-256").and_then(|v| v.to_str().ok());
    if !firma_valida(&app.cfg.wa_secreto, &cuerpo, firma) {
        return Err(Error::sin_permiso());
    }
    let json: Value = serde_json::from_slice(&cuerpo).map_err(|_| Error::invalido("JSON no válido"))?;
    for m in leer_mensajes(&json) {
        // Meta puede repetir un mensaje: solo se atiende la primera vez.
        let nuevo = sqlx::query("insert into mensajes_whatsapp (id) values ($1) on conflict do nothing")
            .bind(&m.id)
            .execute(&app.pool)
            .await?
            .rows_affected()
            == 1;
        if nuevo && let Err(e) = bot::atender(&app, m).await {
            tracing::error!("bot: {e}");
        }
    }
    Ok(StatusCode::OK)
}
