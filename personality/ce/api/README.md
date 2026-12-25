# rp-ce-api (a prototype)

**Nothing may depend on this crate until the owner has picked the legacy
layer's design** (ADR-0043 is Proposed). It was written to try the recommended
one.

| Part | Fits |
|---|---|
| `numbers`: the published function numbers | any design |
| `Entry`, `Library`: binding to functions beside the program | the recommended design; a design with separate services would bind to its own thin library the same way |
| `traps`: reading a jump to a reserved address | any design; who serves it is ADR-0043's rule 6, not picked |
| `handles`: a table inside the program's process | the recommended design only |

No crate depends on it. The design: `docs/design/legacy-layer.md`.
