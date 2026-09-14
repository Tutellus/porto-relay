# Imágenes de hw-relay en Tutellus

`.github/workflows/pipeline.yaml` sigue la convención de
`stakiny-platform/.github/workflows/pipeline.yaml`:

| Evento | Resultado |
| --- | --- |
| Pull request | Formato, tests N02 y compilación AMD64, sin login ni publicación |
| Push a `develop` | Publica `registry.jointheredpill.com/hw-relay:<SHA de 8 caracteres>` |
| Push de tag | Publica `registry.jointheredpill.com/hw-relay:<tag exacto>` |

Los tags deben ser válidos como tags Docker (máximo 128 caracteres, sin `/` ni `+`).
No se transforma el tag de Git silenciosamente. El resumen de Actions conserva
el commit y la referencia `registry.jointheredpill.com/hw-relay@sha256:…` para
configurar `HW_RELAY_IMAGE` en `tutellus-stack`. Usar el digest para desplegar;
un tag por sí solo puede sobrescribirse. El pipeline publica, no despliega.

## Validación

Antes del build se comprueba el formato con nightly y se ejecuta
`cargo +stable test --locked --test tests storage::admission:: -- --include-ignored --test-threads=1`
contra un PostgreSQL 17.6 efímero. Incluye los contratos N02 en memoria y Postgres,
la actualización desde el esquema 31 y las demás pruebas del módulo. No necesita
Supabase, RPC, fondos ni claves del relay. `SQLX_OFFLINE=true` usa la metadata
versionada para compilar. Este control no sustituye la campaña E2E de Sepolia ni
el resto de pruebas del repositorio.

Las PR usan runners GitHub efímeros. La publicación requiere un runner Tutellus
con etiquetas `self-hosted`, `linux`, `x64`, Docker y acceso al registro. Cada job
usa su propio Docker config y builder (`use: false` y nombre explícito), siguiendo
la corrección de concurrencia del pipeline de referencia.

## Activación pendiente

El checkout local se llama `hw-relay`, pero el repositorio encontrado en GitHub
es `Tutellus/porto-relay`. En la comprobación del 2026-09-14 solo tenía `main`;
`origin` conserva `porto-mirrors/relay.git` (upstream Ithaca). El remoto
`tutellus` apunta a `git@github.com:Tutellus/porto-relay.git` para publicar la
rama de entrega. La PR se dirige a `main`, la rama existente en GitHub.

1. Revisar/integrar la entrega conjunta de N02, TLS y pipeline.
2. Preparar `develop` para activar la convención de publicación de Tutellus.
3. Dar acceso a ese repositorio al runner y a los secretos de organización
   `DOCKER_USERNAME` y `DOCKER_PASSWORD`, o configurarlos como secretos del repo.
   Las consultas de runners y secretos visibles para `Tutellus/porto-relay`
   devolvieron listas vacías; no se ha validado disponibilidad efectiva.
4. Revisar el resultado de la primera PR/build en Actions. El antiguo
   `release.yml` de Ithaca se sustituye para evitar publicaciones duplicadas y
   notificaciones a `ithacaxyz/porto`.

TLS en SQLx y la conexión de solo lectura a Supabase ya están validados localmente;
ver [POSTGRES_TLS.md](POSTGRES_TLS.md). La aceptación completa del relay en Supabase
sigue pendiente. Tampoco fija las bases mutables del Dockerfile: el digest publicado
identifica el artefacto exacto, pero reconstruirlo más tarde no garantiza los mismos
bytes. La validación completa de Supabase y la fijación de las bases forman parte
de la entrega del relay pendiente.

No se publica `relay-stress` ni `relay-chainwalker`: el stack `humanwallet-relay`
solo consume el binario principal. No se envían notificaciones Discord en este
pipeline; el registro externo y la referencia de despliegue quedan en Actions.

Referencias de las acciones: [Buildx](https://github.com/docker/setup-buildx-action),
[build/push](https://github.com/docker/build-push-action),
[login](https://github.com/docker/login-action).

## Comprobación local del pipeline (2026-09-14)

- YAML y actionlint 1.7.12: correctos (sin ShellCheck instalado).
- Sintaxis Bash de todos los pasos: correcta.
- Diez escenarios de refs/tags: develop, tags con/sin prefijo v, PR,
  rama no publicable, slash, signo +, longitud máxima/excedida y texto shell.
- Verificados requisito `validate`, login/push solo en eventos publicables y
  selección explícita del builder.
- No se ha ejecutado Actions ni construido/publicado una imagen con este pipeline.
  La validación inicial del workflow fue estática; las pruebas Rust se ejecutaron
  posteriormente durante la implementación TLS, como se indica a continuación.

Actualización TLS: el job `validate` ejecuta también `scripts/check-postgres-tls.py`.
Los seis tests TLS y tres N02 sobre TLS se han ejecutado localmente con éxito;
la primera ejecución del pipeline en GitHub sigue pendiente.
