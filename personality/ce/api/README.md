# rp-ce-api

The interface the legacy layer's parts are built against (ADR-0043): the
published function numbers, binding by number or name, jumps to reserved
addresses, handles. No heap, no `unsafe`. The design:
`docs/design/legacy-layer.md`. Nothing uses it yet; the loader
(`personality/ce/host`) and the libraries (`hal/ce`) are to.
