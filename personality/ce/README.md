# personality/ce/

`api` (`rp-ce-api`): a prototype of the proposed interface, nothing built on it until the owner picks the design; `cab`, `setup`: installers' files. The proposed design: `docs/design/legacy-layer.md`, ADR-0043.

Clean-room reimplementations of the WM5/WM6.x system DLLs (coredll, aygshell, commctrl, ws2, gx, libGLES_CL + EGL...). Coverage is driven by `tests/compat/`. Layer: Personality.
