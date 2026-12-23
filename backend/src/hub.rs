//! Conexiones en vivo de los motoristas. Vive en memoria: sirve para un solo servidor.
use serde_json::Value;
use std::{collections::HashMap, sync::Mutex};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

#[derive(Default)]
pub struct Hub(Mutex<HashMap<i64, Vec<UnboundedSender<String>>>>);

impl Hub {
    pub fn conectar(&self, motorista: i64) -> UnboundedReceiver<String> {
        let (tx, rx) = unbounded_channel();
        self.0.lock().unwrap().entry(motorista).or_default().push(tx);
        rx
    }
    pub fn enviar(&self, motorista: i64, mensaje: &Value) {
        let mut mapa = self.0.lock().unwrap();
        if let Some(lista) = mapa.get_mut(&motorista) {
            lista.retain(|tx| tx.send(mensaje.to_string()).is_ok());
            if lista.is_empty() {
                mapa.remove(&motorista);
            }
        }
    }
    /// Cierra sus conexiones, por ejemplo al desactivarlo.
    pub fn cerrar(&self, motorista: i64) {
        self.0.lock().unwrap().remove(&motorista);
    }
}
