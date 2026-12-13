# Octagon Lite 0.5
Build with Go 1.25.5 from source on Windows x64 using go build -trimpath -ldflags="-s -w -H=windowsgui" -o Octagon-Lite.exe .
Publish stable GitHub releases in 143kmh/143-octagon-sync with tag lite-v0.5.0 (increment each version) and asset Octagon-Lite.exe. Update version comparison in manage.go for each release. The client checks the most recent 30 releases and opens the selected release page with user confirmation.
## Separate ingress


Use a dedicated public relay with its own IP. Point a DNS-only A record for sync.143aim.club at that relay. Only add AAAA if IPv6 works end to end. Keep the main site proxied. Route the relay to the same deployed web service over a private connection. Do not publish the main origin IP. The example below assumes a private network between relay and web service, with the latter listening on 10.20.0.2 port 3000. Replace this address before deploying. Allow only the relay on that private port. Have a single TLS terminator on the relay.

```caddyfile
sync.143aim.club {
    @desktop {
        method POST
        path /api/octagon/desktop
    }
    handle @desktop {
        request_body {
            max_size 1572864
        }
        reverse_proxy 10.20.0.2:3000 {
            header_up Host 143aim.club
            header_up -CF-Connecting-IP
            header_up X-Real-IP {remote_host}
            header_up X-Forwarded-For {remote_host}
            header_up -Cookie
        }
    }
    handle {
        respond 404
    }
}
```

Use a valid TLS certificate and avoid recording request bodies or Authorization headers. Verify that a POST to /api/octagon/desktop without credentials returns the application's JSON 401 and GET / returns 404. Test a real manifest from a previously affected connection before announcing availability. Only then enable the client's backup checkbox. It retries transport failures and selected HTTP errors using the same bearer token and run ID. No third-party relay is used. There is no fallback for a player who has never obtained a token and cannot sign in to the primary site.
