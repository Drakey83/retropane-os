# personality/ce/

`api` (`rp-ce-api`): the interface: every function's number, binding, trap calls and handles; `cab`, `setup`: installers' files. The design: `docs/design/legacy-layer.md`, ADR-0043.

Clean-room reimplementations of the WM5/WM6.x system DLLs (coredll, aygshell, commctrl, ws2, gx, libGLES_CL + EGL...). Coverage is driven by `tests/compat/`. Layer: Personality.
