#!/usr/bin/env python3
"""Disposable PostgreSQL TLS fixtures; never use production credentials or volumes."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import uuid


def run(args, **kwargs):
    return subprocess.run(args, check=True, capture_output=True, text=True, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--host', default='localhost')
    parser.add_argument('--image', default='postgres:17.6')
    parser.add_argument('command', nargs=argparse.REMAINDER)
    args = parser.parse_args()
    run(['docker', 'image', 'inspect', args.image])
    containers = []
    with tempfile.TemporaryDirectory(prefix='hw-relay-tls-') as directory:
        root = Path(directory)
        # Docker runs postgres as its own uid. Fixtures contain no real secrets.
        root.chmod(0o755)
        try:
            for name in ['ca', 'untrusted']:
                run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes',
                     '-keyout', str(root / f'{name}.key'), '-out', str(root / f'{name}.crt'),
                     '-days', '2', '-subj', f'/CN=Relay TLS fixture {name}',
                     '-addext', 'basicConstraints=critical,CA:TRUE'])
            for name, san in [('server', 'DNS:localhost,DNS:host.docker.internal,IP:127.0.0.1'),
                              ('mismatch', 'DNS:wrong.invalid')]:
                run(['openssl', 'req', '-newkey', 'rsa:2048', '-nodes',
                     '-keyout', str(root / f'{name}.key'), '-out', str(root / f'{name}.csr'),
                     '-subj', f'/CN={name}'])
                (root / f'{name}.ext').write_text(
                    f'subjectAltName={san}\nbasicConstraints=critical,CA:FALSE\n'
                    'keyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n')
                run(['openssl', 'x509', '-req', '-in', str(root / f'{name}.csr'),
                     '-CA', str(root / 'ca.crt'), '-CAkey', str(root / 'ca.key'),
                     '-CAcreateserial', '-out', str(root / f'{name}.crt'), '-days', '1',
                     '-extfile', str(root / f'{name}.ext')])
            ports = {}
            for variant in ['server', 'mismatch', 'plain']:
                name = f'hw-tls-{variant}-{uuid.uuid4().hex[:10]}'
                containers.append(name)
                # Copy keys to the container's tmpfs and apply PostgreSQL ownership.
                setup = '' if variant == 'plain' else (
                    f'cp /fixture/{variant}.key /tmp/server.key && '
                    'chown postgres:postgres /tmp/server.key && chmod 600 /tmp/server.key && ')
                server = 'exec docker-entrypoint.sh postgres'
                if variant != 'plain':
                    server += (' -c ssl=on -c ssl_key_file=/tmp/server.key'
                               f' -c ssl_cert_file=/fixture/{variant}.crt')
                run(['docker', 'run', '-d', '--name', name, '--memory', '256m',
                     '--tmpfs', '/var/lib/postgresql/data', '--tmpfs', '/tmp',
                     '-p', '127.0.0.1::5432', '--mount', f'type=bind,src={root},dst=/fixture,readonly',
                     '-e', 'POSTGRES_PASSWORD=ci-only-password', '-e', 'POSTGRES_DB=relay_tls',
                     '--entrypoint', 'sh', args.image, '-ec', setup + server])
                port = json.loads(run(['docker', 'inspect', name]).stdout)[0][
                    'NetworkSettings']['Ports']['5432/tcp'][0]['HostPort']
                ports[variant] = port
                for _ in range(60):
                    ready = subprocess.run(['docker', 'exec', name, 'pg_isready', '-h', '127.0.0.1', '-U', 'postgres'],
                                           capture_output=True)
                    if ready.returncode == 0:
                        break
                    time.sleep(0.5)
                else:
                    raise RuntimeError('PostgreSQL fixture did not become ready')
            values = {'PGSSLROOTCERT': str(root / 'ca.crt'),
                      'RELAY_TLS_BAD_CA': str(root / 'untrusted.crt'),
                      'RELAY_TLS_MISSING_CA': str(root / 'missing.crt'),
                      'RELAY_TLS_LOCAL_FIXTURE': '1'}
            for key, variant in [('RELAY_TLS_TEST_URL', 'server'),
                                 ('RELAY_TLS_MISMATCH_URL', 'mismatch'),
                                 ('RELAY_TLS_PLAIN_URL', 'plain')]:
                values[key] = (f'postgres://postgres:ci-only-password@{args.host}:'
                               f'{ports[variant]}/relay_tls?sslmode=verify-full')
            # N02 can run through the same TLS fixture, including SQLx migrations.
            values['DATABASE_URL'] = values['RELAY_TLS_TEST_URL']
            env_file = root / 'client.env'
            env_file.write_text(''.join(f'{k}={v}\n' for k, v in values.items()))
            env_file.chmod(0o600)
            command = args.command
            if command and command[0] == '--':
                command = command[1:]
            if not command:
                command = ['bash', '-ec',
                           'cargo +stable test --locked --test postgres_tls -- --ignored --test-threads=1\n'
                           'cargo +stable test --locked --test tests storage::admission:: -- --include-ignored --test-threads=1']
            command = [x.replace('{fixture_dir}', str(root)).replace('{env_file}', str(env_file))
                       for x in command]
            result = subprocess.run(command, env={**os.environ, **values})
            return result.returncode
        finally:
            for name in reversed(containers):
                removed = subprocess.run(['docker', 'rm', '-f', name], capture_output=True)
                if removed.returncode:
                    print(f'Fixture cleanup failed: {name}', flush=True)


if __name__ == '__main__':
    raise SystemExit(main())
