# Backend. Railway usa este archivo solo: no hace falta configurar carpeta ni comandos.
FROM rust:1.97-bookworm AS compilar
WORKDIR /app
COPY backend/ .
RUN cargo build --release --locked

FROM debian:bookworm-slim
# Certificados para hablar por HTTPS con Meta.
COPY --from=compilar /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
WORKDIR /app
# Misma ruta que al compilar, para que también sirva el comando ./target/release/backend.
COPY --from=compilar /app/target/release/backend target/release/backend
USER nobody
CMD ["./target/release/backend"]
