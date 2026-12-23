//! Recorridos completos contra una base PostgreSQL real. Cada prueba crea y borra la suya.
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use backend::{
    App, Ctx,
    config::Config,
    db,
    hub::Hub,
    motorista, rutas, simulador,
    viajes::{self, Punto},
    whatsapp::Whatsapp,
};
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};
use tokio_tungstenite::tungstenite::Message as Ws;
use tower::ServiceExt;

const CENTRO: (f64, f64) = (19.0528, -70.1494);
static N: AtomicU32 = AtomicU32::new(0);

struct Prueba {
    app: Ctx,
    base: String,
    servidor: String,
}

impl Prueba {
    async fn nueva() -> Self {
        let servidor = std::env::var("PRUEBAS_URL").unwrap_or_else(|_| "postgres://motores:motores@localhost".into());
        let base = format!("prueba_{}_{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst));
        let mut c = PgConnection::connect(&format!("{servidor}/postgres")).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("create database {base}"))).execute(&mut c).await.unwrap();
        let url = format!("{servidor}/{base}");
        let cfg = Config {
            database_url: url.clone(),
            puerto: 0,
            url_publica: "https://demo.test".into(),
            admin_clave: "clave-de-pruebas".into(),
            wa_verificacion: "verifica".into(),
            wa_secreto: "secreto".into(),
            wa: None,
            simulados: 0,
        };
        let app = Arc::new(App { pool: db::conectar(&url).await.unwrap(), wa: Whatsapp::nuevo(&cfg), hub: Hub::default(), cfg });
        Self { app, base, servidor }
    }
    async fn fin(self) {
        self.app.pool.close().await;
        let mut c = PgConnection::connect(&format!("{}/postgres", self.servidor)).await.unwrap();
        sqlx::query(AssertSqlSafe(format!("drop database {} with (force)", self.base))).execute(&mut c).await.unwrap();
    }
    async fn pedir(&self, metodo: &str, ruta: &str, token: &str, cuerpo: Value) -> (StatusCode, Value) {
        let r = Request::builder()
            .method(metodo)
            .uri(ruta)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(cuerpo.to_string()))
            .unwrap();
        let r = rutas(self.app.clone()).oneshot(r).await.unwrap();
        let estado = r.status();
        let b = to_bytes(r.into_body(), 1 << 20).await.unwrap();
        (estado, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }
    async fn webhook(&self, cuerpo: String, secreto: &str) -> StatusCode {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secreto.as_bytes()).unwrap();
        mac.update(cuerpo.as_bytes());
        let firma = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        let r = Request::post("/whatsapp/webhook").header("x-hub-signature-256", firma).body(Body::from(cuerpo)).unwrap();
        rutas(self.app.clone()).oneshot(r).await.unwrap().status()
    }
    /// Envía un mensaje del pasajero como lo haría Meta.
    async fn escribe(&self, quien: &str, mut m: Value) {
        m["id"] = json!(format!("wamid.{}", N.fetch_add(1, Ordering::SeqCst)));
        m["from"] = json!(quien);
        m["from_user_id"] = json!(format!("DO.{quien}"));
        let cuerpo = json!({ "entry": [{ "changes": [{ "value": { "messages": [m],
            "contacts": [{ "wa_id": quien, "user_id": format!("DO.{quien}"), "profile": { "name": "Ana" } }] } }] }] });
        assert_eq!(self.webhook(cuerpo.to_string(), "secreto").await, StatusCode::OK);
    }
    async fn texto(&self, quien: &str, t: &str) {
        self.escribe(quien, json!({ "type": "text", "text": { "body": t } })).await;
    }
    async fn ubica(&self, quien: &str, lat: f64, lon: f64) {
        self.escribe(quien, json!({ "type": "location", "location": { "latitude": lat, "longitude": lon } })).await;
    }
    async fn toca(&self, quien: &str, id: &str) {
        let tipo = if id.starts_with("lugar") { "list_reply" } else { "button_reply" };
        self.escribe(quien, json!({ "type": "interactive", "interactive": { "type": tipo, tipo: { "id": id, "title": "x" } } }))
            .await;
    }
    fn mensajes(&self) -> Vec<(String, Value)> {
        let Whatsapp::Simulado(m) = &self.app.wa else { unreachable!() };
        m.lock().unwrap().clone()
    }
    fn ultimo(&self) -> String {
        self.mensajes().last().unwrap().1.to_string()
    }
    async fn motorista(&self, i: i64, metros: f64) -> (i64, String) {
        let tel = format!("809555{i:04}");
        let (e, r) = self
            .pedir(
                "POST",
                "/admin/motoristas",
                "clave-de-pruebas",
                json!({ "nombre": format!("M{i}"), "telefono": tel, "placa": format!("K{i}"), "pin": "1234" }),
            )
            .await;
        assert_eq!(e, StatusCode::CREATED);
        let id = r["id"].as_i64().unwrap();
        let (_, r) = self.pedir("POST", "/motorista/entrar", "", json!({ "telefono": tel, "pin": "1234" })).await;
        let token = r["token"].as_str().unwrap().to_string();
        assert_eq!(self.pedir("POST", "/motorista/estado", &token, json!({ "conectado": true })).await.0, StatusCode::NO_CONTENT);
        motorista::ubicar(&self.app, id, Punto { lat: CENTRO.0 + metros / 111_000.0, lon: CENTRO.1 }).await.unwrap();
        (id, token)
    }
    /// Lleva al pasajero hasta la búsqueda y devuelve el viaje.
    async fn busca(&self, quien: &str) -> i64 {
        self.texto(quien, "Hola, quiero un motor").await;
        self.ubica(quien, CENTRO.0, CENTRO.1).await;
        self.toca(quien, "lugar:2").await;
        let id: i64 = sqlx::query_scalar("select max(id) from viajes").fetch_one(&self.app.pool).await.unwrap();
        self.toca(quien, &format!("confirmar:{id}")).await;
        id
    }
    async fn ofertas(&self, viaje: i64, respuesta: &str) -> Vec<i64> {
        sqlx::query_scalar("select motorista_id from ofertas where viaje_id = $1 and respuesta = $2 order by motorista_id")
            .bind(viaje)
            .bind(respuesta)
            .fetch_all(&self.app.pool)
            .await
            .unwrap()
    }
    async fn estado(&self, viaje: i64) -> String {
        viajes::obtener(&self.app.pool, viaje).await.unwrap().estado
    }
    async fn vencer(&self, viaje: i64) {
        sqlx::query("update viajes set ronda_vence = now() - interval '1 second' where id = $1")
            .bind(viaje)
            .execute(&self.app.pool)
            .await
            .unwrap();
        viajes::procesar_vencidos(&self.app).await.unwrap();
    }
}

#[tokio::test]
async fn viaje_completo_con_un_solo_ganador() {
    let p = Prueba::nueva().await;
    let mut m = vec![];
    for i in 1..=5 {
        m.push(p.motorista(i, i as f64 * 200.0).await);
    }
    let v = p.busca("18095550001").await;
    let cercanos: Vec<i64> = m[..3].iter().map(|x| x.0).collect();
    assert_eq!(p.ofertas(v, "pendiente").await, cercanos);

    // Los tres aceptan a la vez.
    let ruta = format!("/viajes/{v}/aceptar");
    let (a, b, c) = tokio::join!(
        p.pedir("POST", &ruta, &m[0].1, json!({})),
        p.pedir("POST", &ruta, &m[1].1, json!({})),
        p.pedir("POST", &ruta, &m[2].1, json!({}))
    );
    let r = [a, b, c];
    assert_eq!(r.iter().filter(|x| x.0 == StatusCode::OK).count(), 1);
    assert_eq!(r.iter().filter(|x| x.1["error"] == "Este viaje ya fue tomado").count(), 2);
    let g = r.iter().position(|x| x.0 == StatusCode::OK).unwrap();
    assert_eq!(r[g].1["viaje"]["pasajero_telefono"], "18095550001");
    // Quien no fue avisado no puede aceptar ni avanzar el viaje.
    assert_eq!(p.pedir("POST", &format!("/viajes/{v}/recoger"), &m[4].1, json!({})).await.0, StatusCode::CONFLICT);

    let codigo: String = sqlx::query_scalar("select codigo from viajes").fetch_one(&p.app.pool).await.unwrap();
    assert!(p.ultimo().contains(&format!("https://demo.test/v/{codigo}")));
    let (e, mapa) = p.pedir("GET", &format!("/seguimiento/{codigo}"), "", json!({})).await;
    assert_eq!((e, mapa["motorista"]["lat"].is_f64()), (StatusCode::OK, true));
    assert!(!mapa.to_string().contains("18095550001"));

    assert_eq!(p.pedir("POST", &format!("/viajes/{v}/terminar"), &m[g].1, json!({})).await.0, StatusCode::CONFLICT);
    assert_eq!(p.pedir("POST", &format!("/viajes/{v}/recoger"), &m[g].1, json!({})).await.0, StatusCode::OK);
    p.toca("18095550001", &format!("cancelar:{v}")).await;
    assert_eq!(p.estado(v).await, "en_curso");
    assert_eq!(p.pedir("POST", &format!("/viajes/{v}/terminar"), &m[g].1, json!({})).await.0, StatusCode::OK);
    p.toca("18095550001", &format!("calificar:{v}:bueno")).await;
    assert!(p.ultimo().contains("Gracias"));
    assert_eq!(p.pedir("GET", &format!("/seguimiento/{codigo}"), "", json!({})).await.0, StatusCode::NOT_FOUND);
    let h = p.pedir("GET", "/motorista/historial", &m[g].1, json!({})).await.1;
    assert_eq!((h["viajes_hoy"].as_i64(), h["viajes"][0]["calificacion"].as_str()), (Some(1), Some("bueno")));
    assert_eq!(h["total_hoy"], h["viajes"][0]["precio"]);
    p.fin().await;
}

#[tokio::test]
async fn dos_rondas_y_luego_no_hay_motores() {
    let p = Prueba::nueva().await;
    let mut m = vec![];
    for i in 1..=7 {
        m.push(p.motorista(i, i as f64 * 100.0).await);
    }
    let v = p.busca("18095550002").await;
    p.vencer(v).await;
    assert_eq!(p.ofertas(v, "perdida").await, m[..3].iter().map(|x| x.0).collect::<Vec<_>>());
    assert_eq!(p.ofertas(v, "pendiente").await, m[3..6].iter().map(|x| x.0).collect::<Vec<_>>());
    // Uno de la primera ronda llega tarde.
    assert_eq!(p.pedir("POST", &format!("/viajes/{v}/aceptar"), &m[0].1, json!({})).await.0, StatusCode::CONFLICT);
    // Si los tres rechazan, no se espera el tiempo restante.
    for x in &m[3..6] {
        p.pedir("POST", &format!("/viajes/{v}/rechazar"), &x.1, json!({})).await;
    }
    assert_eq!(p.estado(v).await, "sin_motorista");
    assert!(p.ultimo().contains("No hay motores disponibles"));
    // Puede volver a pedir.
    p.toca("18095550002", "pedir").await;
    assert!(p.ultimo().contains("send_location"));
    p.fin().await;
}

#[tokio::test]
async fn si_el_motorista_cancela_se_busca_otro() {
    let p = Prueba::nueva().await;
    let a = p.motorista(1, 100.0).await;
    let b = p.motorista(2, 200.0).await;
    let v = p.busca("18095550003").await;
    p.pedir("POST", &format!("/viajes/{v}/aceptar"), &a.1, json!({})).await;
    assert_eq!(p.pedir("POST", &format!("/viajes/{v}/cancelar"), &a.1, json!({})).await.0, StatusCode::OK);
    assert_eq!((p.estado(v).await.as_str(), p.ofertas(v, "pendiente").await), ("buscando", vec![b.0]));
    assert_eq!(p.pedir("POST", &format!("/viajes/{v}/aceptar"), &b.1, json!({})).await.0, StatusCode::OK);
    // El pasajero todavía puede cancelar y el motorista queda libre.
    p.texto("18095550003", "cancelar").await;
    assert_eq!(p.estado(v).await, "cancelado");
    let v2 = p.busca("18095550004").await;
    assert_eq!(p.ofertas(v2, "pendiente").await.len(), 2);
    p.fin().await;
}

#[tokio::test]
async fn un_motorista_no_toma_dos_viajes() {
    let p = Prueba::nueva().await;
    let a = p.motorista(1, 100.0).await;
    let (v1, v2) = (p.busca("18095550005").await, p.busca("18095550006").await);
    let (r1, r2) = (format!("/viajes/{v1}/aceptar"), format!("/viajes/{v2}/aceptar"));
    let (x, y) = tokio::join!(p.pedir("POST", &r1, &a.1, json!({})), p.pedir("POST", &r2, &a.1, json!({})));
    let mut e = [x.0, y.0];
    e.sort();
    assert_eq!(e, [StatusCode::OK, StatusCode::CONFLICT]);
    p.fin().await;
}

#[tokio::test]
async fn webhook_firma_repetidos_y_usuario_sin_telefono() {
    let p = Prueba::nueva().await;
    let cuerpo = json!({ "entry": [{ "changes": [{ "value": { "messages": [
        { "id": "wamid.fijo", "from_user_id": "DO.oculto", "type": "text", "text": { "body": "hola" } }] } }] }] })
    .to_string();
    assert_eq!(p.webhook(cuerpo.clone(), "otro").await, StatusCode::UNAUTHORIZED);
    assert!(p.mensajes().is_empty());
    p.webhook(cuerpo.clone(), "secreto").await;
    p.webhook(cuerpo, "secreto").await;
    assert_eq!(p.mensajes().len(), 1);
    assert_eq!(p.mensajes()[0].0, "DO.oculto");
    // Mensajes de estado de Meta, sin contenido.
    assert_eq!(
        p.webhook(json!({ "entry": [{ "changes": [{ "value": { "statuses": [{}] } }] }] }).to_string(), "secreto").await,
        StatusCode::OK
    );

    let ok = "/whatsapp/webhook?hub.mode=subscribe&hub.verify_token=verifica&hub.challenge=77";
    assert_eq!(p.pedir("GET", ok, "", json!({})).await, (StatusCode::OK, json!(77)));
    assert_eq!(p.pedir("GET", &ok.replace("verifica", "x"), "", json!({})).await.0, StatusCode::FORBIDDEN);
    p.fin().await;
}

#[tokio::test]
async fn conversacion_guiada() {
    let p = Prueba::nueva().await;
    let q = "18095550007";
    p.texto(q, "asdf").await;
    assert!(p.ultimo().contains("No te entendí"));
    p.texto(q, "hola").await;
    p.texto(q, "calle duarte").await;
    assert!(p.ultimo().contains("send_location"));
    p.ubica(q, CENTRO.0, CENTRO.1).await;
    assert!(p.ultimo().contains("Ver lugares"));
    p.ubica(q, CENTRO.0 + 0.01, CENTRO.1).await;
    assert!(p.ultimo().contains("¿Lo pedimos?"));
    // Otra persona no puede tocar su viaje.
    let v: i64 = sqlx::query_scalar("select id from viajes").fetch_one(&p.app.pool).await.unwrap();
    p.toca("18095550008", &format!("cancelar:{v}")).await;
    assert_eq!(p.estado(v).await, "cotizado");
    // Un precio viejo ya no se puede confirmar.
    sqlx::query("update viajes set creado = now() - interval '31 minutes'").execute(&p.app.pool).await.unwrap();
    p.toca(q, &format!("confirmar:{v}")).await;
    assert_eq!(p.estado(v).await, "cancelado");
    assert!(p.ultimo().contains("ya no está activo"));
    p.toca(q, "pedir").await;
    p.ubica(q, CENTRO.0, CENTRO.1).await;
    p.toca(q, "lugar:2").await;
    let v: i64 = sqlx::query_scalar("select max(id) from viajes").fetch_one(&p.app.pool).await.unwrap();
    // Sin motoristas conectados, avisa enseguida.
    p.toca(q, &format!("confirmar:{v}")).await;
    assert_eq!(p.estado(v).await, "sin_motorista");
    p.fin().await;
}

#[tokio::test]
async fn permisos_y_bloqueo_del_pin() {
    let p = Prueba::nueva().await;
    let (id, token) = p.motorista(1, 0.0).await;
    for ruta in ["/admin/viajes", "/admin/motoristas", "/admin/ajustes", "/admin/lugares", "/motorista/actual"] {
        assert_eq!(p.pedir("GET", ruta, "mala", json!({})).await.0, StatusCode::UNAUTHORIZED, "{ruta}");
    }
    let clave = "clave-de-pruebas";
    let mut a = p.pedir("GET", "/admin/ajustes", clave, json!({})).await.1;
    a["tarifa_base"] = json!(60);
    assert_eq!(p.pedir("PUT", "/admin/ajustes", clave, a.clone()).await.0, StatusCode::NO_CONTENT);
    a["rondas"] = json!(0);
    assert_eq!(p.pedir("PUT", "/admin/ajustes", clave, a).await.0, StatusCode::BAD_REQUEST);

    let entrar = |pin: &'static str| p.pedir("POST", "/motorista/entrar", "", json!({ "telefono": "8095550001", "pin": pin }));
    for _ in 0..5 {
        assert_eq!(entrar("0000").await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(entrar("1234").await.0, StatusCode::UNAUTHORIZED, "bloqueado aunque el PIN sea correcto");
    // El administrador le pone un PIN nuevo: se desbloquea y se cierran sus sesiones.
    assert_eq!(
        p.pedir("PATCH", &format!("/admin/motoristas/{id}"), clave, json!({ "pin": "5678" })).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(p.pedir("GET", "/motorista/actual", &token, json!({})).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(entrar("5678").await.0, StatusCode::OK);
    p.fin().await;
}

#[tokio::test]
async fn avisos_en_vivo() {
    let p = Prueba::nueva().await;
    let (id, token) = p.motorista(1, 100.0).await;
    let oyente = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/motorista/ws", oyente.local_addr().unwrap());
    let servidor = tokio::spawn(axum::serve(oyente, rutas(p.app.clone())).into_future());

    let (mut malo, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    malo.send(Ws::text(r#"{"tipo":"entrar","token":"x"}"#)).await.unwrap();
    assert!(malo.next().await.unwrap().unwrap().to_string().contains("sin_permiso"));

    let (mut s, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    s.send(Ws::text(json!({ "tipo": "entrar", "token": token }).to_string())).await.unwrap();
    let mut lee = async || -> Value {
        let m = tokio::time::timeout(Duration::from_secs(5), s.next()).await.unwrap().unwrap().unwrap();
        serde_json::from_str(m.to_text().unwrap()).unwrap()
    };
    assert_eq!(lee().await["tipo"], "actual");
    let v = p.busca("18095550009").await;
    let sol = lee().await;
    assert_eq!((sol["tipo"].as_str(), sol["viaje_id"].as_i64()), (Some("solicitud"), Some(v)));
    assert!(!sol.to_string().contains("18095550009"));
    p.texto("18095550009", "cancelar").await;
    assert_eq!(lee().await["motivo"], "cancelada");
    s.send(Ws::text(r#"{"tipo":"ubicacion","lat":19.06,"lon":-70.15}"#)).await.unwrap();
    let mut lat = 0.0;
    for _ in 0..50 {
        lat = sqlx::query_scalar("select st_y(ubicacion::geometry) from motoristas where id = $1")
            .bind(id)
            .fetch_one(&p.app.pool)
            .await
            .unwrap();
        if lat == 19.06 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(lat, 19.06);
    servidor.abort();
    p.fin().await;
}

#[tokio::test]
async fn el_simulador_completa_un_viaje() {
    let mut p = Prueba::nueva().await;
    Arc::get_mut(&mut p.app).unwrap().cfg.simulados = 3;
    simulador::preparar(&p.app).await.unwrap();
    simulador::paso(&p.app, 0).await.unwrap();
    let v = p.busca("18095550010").await;
    let mut vistos = vec![];
    for _ in 0..200 {
        simulador::paso(&p.app, 0).await.unwrap();
        let e = p.estado(v).await;
        if vistos.last() != Some(&e) {
            vistos.push(e)
        }
        if vistos.last().unwrap() == "terminado" {
            break;
        }
    }
    assert_eq!(vistos, ["asignado", "en_curso", "terminado"]);
    p.fin().await;
}
