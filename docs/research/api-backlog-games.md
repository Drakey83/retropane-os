# CE API backlog, the games' view

> Interface facts only (DLL and function names, how many titles import each), gathered for interoperability from the owner's own copies, which stay local (docs/CLEANROOM.md). Regenerate: `cargo run -p rp-apiscan -- <ROM dirs> --title <name>=<dir> ... --out docs/research/api-backlog-games.md`.

Imports only: what a program looks up while it runs (`GetProcAddress`) isn't seen here. DLLs a title ships itself are left out.

## Titles

| Title | Functions it needs | Only it needs |
|---|---|---|
| Call of Duty 2 | 146 | 10 |
| Virtual Pool Mobile | 183 | 6 |
| Heretic | 188 | 0 |
| Enigmo | 194 | 15 |
| Doom | 200 | 0 |
| Doom II | 200 | 0 |
| Tony Hawk's Pro Skater 2 | 232 | 33 |
| Quake III Arena | 324 | 83 |

## DLLs

| DLL | Titles | Functions used |
|---|---|---|
| `coredll.dll` | 8 | 359 |
| `libgles_cl.dll` | 8 | 76 |
| `gx.dll` | 5 | 7 |
| `aygshell.dll` | 4 | 3 |
| `ws2.dll` | 3 | 19 |
| `mmtimer.dll` | 2 | 5 |
| `ceshell.dll` | 1 | 1 |

## `coredll.dll`

| Titles | Functions |
|---|---|
| 8 | `CreateWindowExW` `DefWindowProcW` `DispatchMessageW` `EnterCriticalSection` `GetDC` `GetModuleFileNameW` `GetTickCount` `InitializeCriticalSection` `LeaveCriticalSection` `LocalFree` `PostQuitMessage` `RegisterClassW` `ShowWindow` `Sleep` `TranslateMessage` `UpdateWindow` `_XcptFilter` `__C_specific_handler` `free` `malloc` `memcpy` `memset` `qsort` `rand` `sprintf` `sqrt` `strcpy` `strlen` `waveOutClose` `waveOutOpen` `waveOutPrepareHeader` `waveOutReset` `waveOutWrite` |
| 7 | `CloseHandle` `CreateFileW` `DeleteCriticalSection` `GetProcAddressW` `LoadLibraryW` `MessageBoxW` `PeekMessageW` `ReadFile` `SetFilePointer` `__adds` `__divs` `__dtos` `__itos` `__muls` `__rt_sdiv` `__rt_sdiv64by64` `__rt_udiv` `__stod` `__stoi` `__utos` `fclose` `fprintf` `fread` `fseek` `ftell` `fwrite` `memcmp` `realloc` `strchr` `strcmp` `waveOutGetNumDevs` `waveOutUnprepareHeader` |
| 6 | `??2@YAPAXI@Z` `??3@YAXPAX@Z` `BeginPaint` `CreateThread` `EndPaint` `FreeLibrary` `GetAsyncKeyState` `GetClientRect` `GetLastError` `GetModuleHandleW` `LocalAlloc` `SetThreadPriority` `__negs` `__subs` `_stricmp` `atoi` `calloc` `feof` `fopen` `printf` `sscanf` `strcat` `strncmp` `strrchr` `strstr` |
| 5 | `ChangeDisplaySettingsEx` `DestroyWindow` `GetSystemMetrics` `ReleaseDC` `SetForegroundWindow` `__dtoi` `__gts` `__itod` `__muld` `atof` `cos` `fflush` `pow` `sin` `strncpy` |
| 4 | `CreateEventW` `EventModify` `GetWindowRect` `OutputDebugStringW` `RegisterHotKey` `SetFocus` `ShowCursor` `_getstdfilex` `_snprintf` `_strnicmp` `acos` `mbstowcs` `toupper` `vfprintf` `vsprintf` `waveOutGetDevCaps` `waveOutGetPosition` |
| 3 | `ClipCursor` `DeleteFileW` `DisableThreadLibraryCalls` `ExitThread` `GetForegroundWindow` `GetLocalTime` `GetStockObject` `GlobalMemoryStatus` `HeapAlloc` `HeapCreate` `HeapDestroy` `LoadCursorW` `LocalReAlloc` `LocalSize` `RegCloseKey` `RegCreateKeyExW` `RegOpenKeyExW` `RegQueryValueExW` `RegSetValueExW` `WaitForSingleObject` `WriteFile` `__addd` `__report_gsfailure` `__security_gen_cookie` `_purecall` `_strupr` `_vsnprintf` `fputc` `fputs` `fscanf` `memchr` `memmove` `mixerGetID` `mixerGetLineControls` `mixerGetLineInfo` `mixerOpen` `mixerSetControlDetails` `setjmp` `vswprintf` `wcslen` `wcstombs` |
| 2 | `CreateMutexW` `DeleteObject` `DialogBoxIndirectParamW` `EndDialog` `FindClose` `FindFirstFileW` `FindNextFileW` `FindResourceW` `FindWindowW` `GetFileAttributesW` `GetFileSize` `GetLocaleInfoW` `GetMessageW` `InterlockedDecrement` `InterlockedIncrement` `LoadAcceleratorsW` `LoadIconW` `LoadResource` `MultiByteToWideChar` `QueryPerformanceCounter` `QueryPerformanceFrequency` `ReleaseCapture` `SetCapture` `SetCursor` `SetRect` `SystemParametersInfoW` `TerminateProcess` `TranslateAcceleratorW` `ValidateRect` `WideCharToMultiByte` `__CxxFrameHandler` `__divd` `__eqd` `__eqs` `__i64tos` `__lts` `__nes` `__rt_udiv64by64` `__rt_urem64by64` `__stoi64` `__stou` `__subd` `__utod` `_snwprintf` `_wcsicmp` `_wtol` `atan2` `atol` `ferror` `fgets` `longjmp` `srand` `strtok` `swprintf` `tan` `waveInAddBuffer` `waveInClose` `waveInGetDevCaps` `waveInGetNumDevs` `waveInOpen` `waveInPrepareHeader` `waveInReset` `waveInStart` `waveInUnprepareHeader` `waveOutGetVolume` `waveOutSetVolume` `wcscmp` `wcsncpy` `wcsrchr` `wcsstr` `wsprintfW` |
| 1 | `??_U@YAPAXI@Z` `??_V@YAXPAX@Z` `?terminate@std@@YAXXZ` `BitBlt` `CallWindowProcW` `CeGetRandomSeed` `ClientToScreen` `CloseClipboard` `CompareFileTime` `CreateBitmap` `CreateCompatibleDC` `CreateDIBSection` `CreateDirectoryW` `CreateFileForMappingW` `CreateFileMappingW` `CreateFontIndirectW` `CreateSolidBrush` `DeleteDC` `EnumWindows` `ExcludeClipRect` `ExtEscape` `FileTimeToLocalFileTime` `FileTimeToSystemTime` `FillRect` `FlushInstructionCache` `FormatMessageW` `GetActiveWindow` `GetClipboardData` `GetCurrentFT` `GetDesktopWindow` `GetDeviceCaps` `GetDlgItemTextW` `GetFileTime` `GetKeyState` `GetObjectW` `GetOpenFileNameW` `GetOwnerProcess` `GetPixel` `GetSaveFileNameW` `GetStoreInformation` `GetSysColorBrush` `GetSystemInfo` `GetSystemPaletteEntries` `GetThreadPriority` `GetUserDefaultLCID` `GetVersionExW` `GetWindow` `GetWindowTextW` `InterlockedCompareExchange` `InvalidateRect` `IsBadCodePtr` `IsBadReadPtr` `IsWindow` `IsWindowVisible` `KernelIoControl` `LoadStringW` `MapViewOfFile` `MoveFileW` `OpenClipboard` `PostMessageW` `RaiseException` `RegDeleteValueW` `RegEnumKeyExW` `RegEnumValueW` `ReleaseMutex` `SelectObject` `SendMessageW` `SetBkColor` `SetCursorPos` `SetLastError` `SetPixel` `SetTextColor` `SetTimer` `SetWindowLongW` `SetWindowPos` `SetWindowTextW` `TerminateThread` `ThreadExceptionExit` `TlsCall` `TlsGetValue` `TlsSetValue` `UnmapViewOfFile` `VirtualAlloc` `VirtualFree` `VirtualProtect` `VirtualQuery` `__CxxThrowException` `__dtoi64` `__dtou` `__ged` `__ges` `__gtd` `__i64tod` `__les` `__ltd` `_clearfp` `_controlfp` `_isctype` `_strrev` `_vsnwprintf` `_wcslwr` `_wcsnicmp` `_wcsupr` `_wfopen` `abs` `atan` `clearerr` `fabs` `fgetc` `fgetpos` `floor` `fmod` `frexp` `fsetpos` `fwprintf` `ldexp` `setvbuf` `sqrtf` `strncat` `strtol` `swscanf` `tolower` `wcscat` `wcschr` `wcscpy` |

## `libgles_cl.dll`

| Titles | Functions |
|---|---|
| 8 | `eglChooseConfig` `eglCreateContext` `eglCreateWindowSurface` `eglDestroyContext` `eglDestroySurface` `eglGetDisplay` `eglInitialize` `eglMakeCurrent` `eglSwapBuffers` `glBindTexture` `glClear` `glClearColorx` `glColorPointer` `glDisable` `glDisableClientState` `glEnable` `glEnableClientState` `glLoadIdentity` `glMatrixMode` `glTexCoordPointer` `glTexImage2D` `glTexParameterx` `glVertexPointer` |
| 7 | `eglTerminate` `glActiveTexture` `glBlendFunc` `glClientActiveTexture` `glCullFace` `glDeleteTextures` `glDrawArrays` `glDrawElements` `glGenTextures` `glOrthox` `glShadeModel` `glTexEnvx` `glViewport` |
| 6 | `eglGetError` `glAlphaFuncx` `glColor4x` `glCompressedTexImage2D` `glDepthFunc` `glDepthMask` `glGetError` `glNormalPointer` `glPixelStorei` `glTranslatex` |
| 5 | `glClearDepthx` `glGetString` `glHint` `glLightxv` `glPopMatrix` `glPushMatrix` |
| 4 | `glFinish` `glLightModelxv` `glLoadMatrixx` `glMaterialxv` `glMultMatrixx` `glRotatex` |
| 3 | `eglGetConfigAttrib` `eglGetConfigs` `glGetIntegerv` `glLightx` `glScissor` |
| 2 | `glDepthRangex` `glFogx` `glFrontFace` `glScalex` |
| 1 | `glFogxv` `glFrustumx` `glLightModelx` `glLineWidthx` `glPolygonOffsetx` `glReadPixels` `glStencilFunc` `glStencilOp` `glTexSubImage2D` |

## `gx.dll`

| Titles | Functions |
|---|---|
| 5 | `?GXOpenInput@@YAHXZ` |
| 4 | `?GXCloseInput@@YAHXZ` |
| 3 | `?GXGetDefaultKeys@@YA?AUGXKeyList@@H@Z` |
| 2 | `?GXOpenDisplay@@YAHPAUHWND__@@K@Z` `?GXResume@@YAHXZ` `?GXSuspend@@YAHXZ` |
| 1 | `?GXCloseDisplay@@YAHXZ` |

## `aygshell.dll`

| Titles | Functions |
|---|---|
| 4 | `SHFullScreen` |
| 1 | `SHCloseApps` `SHSipPreference` |

## `ws2.dll`

| Titles | Functions |
|---|---|
| 3 | `WSAStartup` `bind` `gethostbyname` `htons` `inet_addr` `ioctlsocket` `ntohl` `recvfrom` `sendto` `socket` |
| 2 | `WSACleanup` `htonl` `ntohs` |
| 1 | `closesocket` `connect` `gethostname` `recv` `send` `setsockopt` |

## `mmtimer.dll`

| Titles | Functions |
|---|---|
| 2 | `timeBeginPeriod` `timeGetTime` |
| 1 | `timeGetDevCaps` `timeKillEvent` `timeSetEvent` |

## `ceshell.dll`

| Titles | Functions |
|---|---|
| 1 | `#75` |
