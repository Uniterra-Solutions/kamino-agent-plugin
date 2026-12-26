# T47 stale/Farm CLI replay manifest

`manifest.json` describes the four synthetic stale/Farm simulation-only replay
cases and the refusal/syntax matrix. The replay scripts live in
`fixtures/rpc/position-farm-mainnet/replay/`; they use untouched T40 final-B
raw account bytes plus explicitly marked synthetic exploration and simulation
responses. They are offline acceptance preparation only and do not claim a
mainnet successful simulation (see `docs/position-stale-farm.md`).
