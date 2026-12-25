# Optional 2.12 empty-news HTTP service

The first bounded 2.12 session reached authentication and character-list replies,
then the diagnostic HTTP guard stopped an original news-index request. Offline
review established a well-formed XML root with a `format` attribute and no `item`
children as an accepted static reader path. The independently authored response
`<news format="1"/>` is 18 UTF-8 bytes. This is a candidate for native validation,
not proof that news success is required for login or that character creation works.

## Approach

Add an explicit `mag-portal serve-news` command using the image's existing Rust,
Axum and Tokio dependencies. It starts a separate stateless listener, without
database, ticket keys, OIDC, portal routes, admin routes or outbound requests.
Normal `serve` behavior and all Medius/MAPS configuration remain unchanged.

Adding a route to the regular portal would couple this HTTP-only client path to
its public HTTPS/authentication deployment. A Medius sidecar would couple news
rollouts to both protocol roles. The chosen separate command lets homelab deploy
and roll back news independently using the existing portal image.

## Contract and bounds

- An explicitly required canonical `--index-path` selects one static path ending
  in `/index.xml`. Prefix segments use ASCII letters, digits, hyphens or underscores;
  repeated slashes, dot segments, encoded/dynamic routes, queries and fragments
  are invalid configuration. Maximum path length is 256 bytes.
- Only `GET` requests whose parsed URI matches the configured path, with no query
  and no body, receive HTTP 200,
  `application/xml; charset=utf-8`, `Cache-Control: no-store` and the exact 18 bytes.
  Other methods return 405 with `Allow: GET`; queries and bodies return 400.
  Reading an advertised request body is bounded in bytes and time. The HTTP stack
  may discard raw request-target fragments before Axum receives the parsed URI;
  this service does not validate that original request line. The separately
  qualified client HTTP guard must reject fragments before transport.
- `/healthz` is a separate readiness route. Unknown, encoded and trailing-slash
  paths do not redirect or expose portal/admin functionality.
- Listen on `127.0.0.1:8080` by default; an operator may explicitly bind the
  container address. The deployed Service, private address, source CIDRs and
  native 34-byte base URI belong to homelab/private receipts, not public defaults.
- No runtime content input, original resources or cached game news are needed.
  Adding nonempty news is separate work requiring a qualified contract.
- The client owner separately prepares both original configuration carriers and
  qualifies a per-request local-route HTTP guard. No HLE URI rewrite, fake HTTP
  return, external fetch, new connected GO or automatic deployment follows here.

The user delegated routine implementation choices and prefers focused source
iteration without repeated proposal approvals. Rust and this command boundary
are coordinator implementation choices within that existing authorization.
