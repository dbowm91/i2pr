# Embedded static HTTP sites

With the optional `embedded-eepsites` daemon build feature, an HTTP server tunnel can serve a directory without a separate web server:

```sh
cargo build --locked -p i2pr-daemon --features embedded-eepsites
```

For an existing HTTP server tunnel configuration replace its local TCP target with `target = "static:/absolute/path/to/site"`. The directory must exist at preparation time. This target cannot be combined with a target list, multihoming, `use_ssl`, or `unique_local_address`. Existing Destination and access limits still apply. The normal build does not accept static targets.

Serving is read-only (GET and HEAD). Ranges are supported; directory listings, dotfiles and symbolic links are denied. Each HTTP connection handles one request. Date, server branding and filesystem metadata validators are suppressed; generated error bodies are empty. Site content and normal HTTP behavior can still identify a service. This setting does not guarantee anonymity or alter router network participation.

Use a dedicated directory that contains only content intended for publication.
