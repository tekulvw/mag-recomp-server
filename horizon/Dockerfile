# Source-only build context; runtime data and credentials are supplied separately.
FROM mcr.microsoft.com/dotnet/sdk:10.0@sha256:e70cdb7f80b0348f5cb85f19a8f670fca061f033d57eed12fa003d58b0e06317 AS build
WORKDIR /src
COPY . .
RUN dotnet restore Horizon.Server.sln \
    && dotnet build Horizon.Server.sln -c Release --no-restore \
    && dotnet restore Tests.MagPlugin/Tests.MagPlugin.csproj \
    && dotnet build Tests.MagPlugin/Tests.MagPlugin.csproj -c Release --no-restore

# Offline synthetic tests only. This target never starts a server or a game. The PostgreSQL
# character-store checks run against a throwaway local server, reached over a Unix socket and
# discarded with this stage; durability is pointless for it, so fsync is off.
FROM build AS check
# The official archive stays the default. Only when the install fails (apt-get update exits 0
# even when its fetches fail) are the archive and security sources, deb822 or one-line, pointed
# at the Azure Ubuntu mirror for one more attempt.
RUN install_postgresql() { apt-get update -q \
        && DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends postgresql; } \
    && if ! install_postgresql; then \
        echo "Ubuntu archive install failed; retrying with azure.archive.ubuntu.com" >&2; \
        for sources in /etc/apt/sources.list /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do \
            if [ -f "$sources" ]; then sed -i -E 's#https?://(archive|security)\.ubuntu\.com/ubuntu#http://azure.archive.ubuntu.com/ubuntu#g' "$sources"; fi; \
        done; \
        install_postgresql; \
    fi \
    && rm -rf /var/lib/apt/lists/*
RUN pg="$(ls -d /usr/lib/postgresql/*/bin | sort -V | tail -n1)" \
    && install -d -o postgres -m 0700 /tmp/mag-pg \
    && install -d -o postgres -m 0755 /tmp/mag-pg-socket \
    && su postgres -c "$pg/initdb -D /tmp/mag-pg/data -U postgres --auth=trust >/dev/null" \
    && su postgres -c "$pg/pg_ctl -D /tmp/mag-pg/data -w -l /tmp/mag-pg/server.log -o '-k /tmp/mag-pg-socket -c listen_addresses= -p 55432 -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c max_connections=100' start" \
    && status=0 \
    && MAG_TEST_POSTGRES='Host=/tmp/mag-pg-socket;Port=55432;Username=postgres;Database=postgres' MAG_REQUIRE_POSTGRES_CHECKS=1 \
       dotnet run --project Tests.MagPlugin/Tests.MagPlugin.csproj -c Release --no-build || status=$? \
    && su postgres -c "$pg/pg_ctl -D /tmp/mag-pg/data -m fast -w stop" \
    && rm -rf /tmp/mag-pg /tmp/mag-pg-socket \
    && exit $status

FROM check AS publish
RUN dotnet publish Server.Medius/Server.Medius.csproj -c Release --no-restore -o /out/medius \
    && dotnet publish Server.Dme/Server.Dme.csproj -c Release --no-restore -o /out/dme \
    && dotnet publish Server.UniverseInformation/Server.UniverseInformation.csproj -c Release --no-restore -o /out/muis
RUN mkdir -p /out/licenses/package-notices \
    && cp LICENSE /out/licenses/Horizon-MIT.txt \
    && cp HighResolutionTimer/LICENSE /out/licenses/HighResolutionTimer-MIT.txt \
    && cp licenses/*.txt /out/licenses/ \
    && find /root/.nuget/packages -type f \( -iname '*license*.txt' -o -iname '*license*.md' -o -iname '*license*.html' -o -iname '*notice*.txt' -o -name '*.nuspec' \) \
       -exec cp --parents -t /out/licenses/package-notices/ '{}' +

FROM mcr.microsoft.com/dotnet/runtime:10.0@sha256:b89586dc17781f25531909993658aa8161205ae38b8cec8847df4a8221a403d5 AS runtime
COPY --from=publish /out /app
COPY LICENSE /licenses/horizon-LICENSE
COPY HighResolutionTimer/LICENSE /licenses/HighResolutionTimer-LICENSE
# Operator maintenance CLI (kubectl exec … -- mag-admin …); see docs/admin-cli.md.
RUN printf '#!/bin/sh\nexec dotnet /app/medius/Server.Medius.dll admin "$@"\n' > /usr/local/bin/mag-admin \
    && chmod 0755 /usr/local/bin/mag-admin
WORKDIR /app/medius
ENTRYPOINT ["dotnet", "Server.Medius.dll"]
