use std::env;

pub struct ClavesWhatsapp {
    pub token: String,
    pub numero_id: String,
    pub version: String,
}

pub struct Config {
    pub database_url: String,
    pub puerto: u16,
    pub url_publica: String,
    pub admin_clave: String,
    pub wa_verificacion: String,
    pub wa_secreto: String,
    /// Sin claves, los mensajes se escriben en el registro en vez de enviarse.
    pub wa: Option<ClavesWhatsapp>,
    pub simulados: i64,
}

fn leer(nombre: &str) -> Option<String> {
    env::var(nombre).ok().filter(|v| !v.trim().is_empty())
}
fn exigir(nombre: &str) -> Result<String, String> {
    leer(nombre).ok_or_else(|| format!("falta la variable {nombre}"))
}

impl Config {
    pub fn del_entorno() -> Result<Self, String> {
        let wa = match (leer("WHATSAPP_TOKEN"), leer("WHATSAPP_NUMERO_ID")) {
            (Some(token), Some(numero_id)) => {
                Some(ClavesWhatsapp { token, numero_id, version: leer("WHATSAPP_VERSION").unwrap_or_else(|| "v26.0".into()) })
            }
            (None, None) => None,
            _ => return Err("WHATSAPP_TOKEN y WHATSAPP_NUMERO_ID van juntas".into()),
        };
        let admin_clave = exigir("ADMIN_CLAVE")?;
        if admin_clave.len() < 12 {
            return Err("ADMIN_CLAVE debe tener al menos 12 caracteres".into());
        }
        Ok(Self {
            database_url: exigir("DATABASE_URL")?,
            puerto: leer("PORT").unwrap_or_else(|| "8080".into()).parse().map_err(|_| "PORT no es válido")?,
            url_publica: exigir("URL_PUBLICA")?.trim_end_matches('/').to_string(),
            admin_clave,
            wa_verificacion: exigir("WHATSAPP_VERIFICACION")?,
            wa_secreto: exigir("WHATSAPP_SECRETO")?,
            wa,
            simulados: leer("SIMULADOS").unwrap_or_else(|| "0".into()).parse().map_err(|_| "SIMULADOS no es válido")?,
        })
    }
}
