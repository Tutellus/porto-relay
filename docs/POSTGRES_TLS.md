# PostgreSQL TLS en hw-relay

SQLx 0.8.6 se compila con `tls-rustls-ring`. Cargo.lock solo incorpora las
dependencias `rustls` y `webpki-roots` a sqlx-core; no cambia versiones de paquetes.
La conexión del servicio sigue usando `PgPool::connect` y las migraciones SQLx
existentes, sin una implementación alternativa de TLS.

## Configuración

Para Supabase, usar Session pooler 5432 y una URI con `?sslmode=verify-full`.
Montar la CA pública y definir `PGSSLROOTCERT` con su ruta dentro del contenedor.
En `tutellus-stack/humanwallet-relay` se monta `/app/supabase-ca.crt` como config
versionada. No es un secreto. El arranque comprueba que el archivo existe, es
legible y no está vacío; SQLx valida su contenido, la cadena y el hostname.

La CA procede del enlace que configura el panel oficial de Supabase:
https://supabase-downloads.s3-ap-southeast-1.amazonaws.com/prod/ssl/prod-ca-2021.crt

SHA256 del certificado (DER, `openssl x509 -fingerprint -sha256`):
`80:70:25:AD:50:D4:ED:21:9D:2C:9C:7D:29:9C:00:4F:82:4E:B0:0C:F7:F6:5A:FE:F6:07:D0:7B:72:E6:CA:FA`.
Caduca el 26-abr-2031. Si Supabase rota la CA, actualizar la config, verificarla
contra la fuente oficial y volver a ejecutar la prueba de conexión.

Habilitar la feature no obliga por sí solo a cifrar todas las conexiones: el modo
lo decide la configuración. El stack exige `verify-full`; las DB locales de
desarrollo pueden seguir usando explícitamente su configuración anterior.

## Pruebas reproducibles

Con Rust stable, Docker, OpenSSL y `postgres:17.6` disponible localmente:

```bash
SQLX_OFFLINE=true python3 scripts/check-postgres-tls.py
```

El script crea tres PostgreSQL efímeros con puertos aleatorios en loopback,
certificados de prueba, datos en tmpfs y credenciales sintéticas. Ejecuta:

- CA y hostname válidos, statements preparados, transacción de solo lectura y
  tres conexiones físicas sucesivas.
- Rechazo de CA desconocida, CA ausente, hostname incorrecto y servidor sin TLS.
- Recuperación del pool después de terminar una conexión de la propia fixture;
  el reemplazo debe tener un PID distinto y seguir usando TLS.
- Contratos N02 de memoria/Postgres y migración desde esquema 31 sobre TLS.

El pipeline ejecuta estos controles antes de publicar. El script admite una
orden alternativa después de `--`, para ejecutar Cargo en un contenedor local;
`{fixture_dir}` y `{env_file}` se sustituyen en los argumentos sin shell eval.
`--host host.docker.internal` permite alcanzar los puertos desde Docker Desktop /
OrbStack. La orden recibe las variables de las fixtures, nunca credenciales reales.

Para comprobar un Supabase existente, preparar privadamente `RELAY_TLS_TEST_URL`
con `verify-full` y `PGSSLROOTCERT`. Ejecutar **solo**:

```bash
SQLX_OFFLINE=true cargo test --locked --test postgres_tls \
  -- --exact verified_tls_read_only_reconnect --ignored
```

Ese test solo hace SELECT, BEGIN READ ONLY y ROLLBACK; cierra sus propias
conexiones. Los tests destructivos de conexión están separados y requieren
`RELAY_TLS_LOCAL_FIXTURE=1`. No ejecutar la batería de fixtures contra bases reales.
Los tests N02 ejecutan migraciones y escrituras y se reservan para DBs desechables.

## Evidencia del 2026-09-14

- Seis tests TLS locales: PASS.
- Tres tests N02 sobre PostgreSQL 17.6 con TLS: PASS (incluye migración 31 → 32).
- Supabase `HW_RELAY_STAGING` (`gecemwzwnewaacuqhpkh`), Session pooler: PASS con
  SQLx 0.8.6 y `verify-full`, tres conexiones y seis consultas preparadas. Además
  se impuso `default_transaction_read_only=on` y un timeout de sentencia de 10 s.
- Binario completo: `cargo build --locked --offline --bin relay` PASS; `--help`
  PASS sin red. Compilación local `linux/arm64`, perfil dev, SHA256
  `64b7b50425a801d2d6aa51c3e82f881dab9967aeff34be047af1cbac11a70998`.
- Formato nightly de todo el repo, actionlint del pipeline, sintaxis Python/Bash,
  compose y config Swarm: PASS. Arranque con CA ausente: rechazo verificado.
- En el primer intento, el test de hostname esperaba el nombre interno del error;
  se ajustó al texto de Rustls tras consultar su fuente. La batería final pasa.

En un pooler, `pg_stat_ssl` describe el tramo pooler → PostgreSQL, no la conexión
del cliente. No se utiliza ese valor para acreditar el TLS externo de Supabase;
la prueba exige `verify-full` en las opciones del cliente y conexión exitosa.

No se han migrado datos a Supabase, arrancado otro emisor ni modificado el relay
Sepolia activo. La imagen release AMD64, publicación y ejecución real del pipeline
siguen pendientes; las pruebas locales no acreditan esas etapas. Tampoco se ha
repetido aquí la campaña completa de Wallet/Sepolia.

Fuente: [soporte TLS en SQLx 0.8.6](https://docs.rs/sqlx/0.8.6/sqlx/#tls-support).
