# Dell's library for Axim programs (`AximSDK.dll`), read in full

From the code of the A08 ROM's copy (2026-12-25, R740); every call it exports,
as facts. Old Axim programs load it by name. Ours will answer the same calls
from the legacy layer (ADR-0043). Confidence: D (Dell's code), high, unless
said. The library's own code is not in this repository.

**Every call** takes one pointer and answers a number: 0 done, 1 no pointer
given, 2 not supported, 3 the system refused, 4 not an Axim (the check always
passes in this copy). Others by group, below.

| Calls | What they give or do | Own errors |
|---|---|---|
| `GetManufacturer`, `GetProcessorModel`, `GetSDKVer` | fixed texts: "Dell Inc.", "PXA270", "1.0" | |
| `GetProcessorStepping` | A0, A1, B0, C0 or C5 from the processor's ID (0, 1, 2 or 3, 4, 7) | `0x201` |
| `GetRomDate`, `GetRomVersion`, `GetRamSize`, `GetRomSize` | the bootloader's information page: date, three letters ("A08"), MB of each | |
| `GetFlashManufacturer`, `GetFlashChipModel` | texts from the kernel's device information | |
| `GetProcessorPowerMode`, `SetProcessorPowerMode` | 1 automatic, 2 and 3 between, 4 the lowest-numbered kernel level ([clocks.md](clocks.md)); a manual mode switches the automatic one off first | `0x202`-`0x204` |
| `GetLCMManufacturer`, `GetLCMModel` | Samsung or Sharp, "3.7 TFT" or "3.5 TFT", from the board's panel type ([cpld.md](cpld.md)) | |
| `GetDeviceConfig` | `0x111` with a 3.7" panel, else `0x110` or `0x10` | |
| `GetBrightnessMaxLevel`, `Get`/`SetCurrentBrightness`, `Get`/`SetACBrightness`, `Get`/`SetBatteryBrightness` | the backlight driver's steps; each kept apart for battery and dock, "current" being whichever is in use | `0x501`-`0x504` |
| `GetAudioCap` | always `0x11111`: automatic gain, bass, microphone gain, treble and 3D all there | |
| `Get`/`SetAutoGainStatus` | microphone gain by itself, on or off | `0x601`-`0x603` |
| `Get`/`SetMicrophoneGainLevel`, `...MaxLevel` | 0 to 6 | `0x606` past it |
| `Get`/`SetBassBoostLevel`, `...TrebleLevel`, `...3DLevel`, each `MaxLevel` | 0 to 8 | `0x605`, `0x607`, `0x607` past it |
| `GetBTDriverVersion`, `GetBTFirmwareVersion` | fixed texts, "3.12" and "2.12", not asked of the radio | |
| `GetBTMacAddress` | the radio's address, when it is on | `0x1001` |
| `Get`/`SetBTPowerState` | 0 off, 1 on, 2 on and discoverable | `0x1003`, `0x1004` |
| `SetBTReset`, `GetBTModuleReleaseDate`, `GetWLANModuleReleaseDate` | never supported: 2 | |
| `GetWLANDriverVersion`, `GetWLANFirmwareVersion`, `GetWLANMacAddress` | asked of the radio's driver, so only with Wi-Fi on | `0x2001`, `0x2002` |
| `Get`/`SetWLANPowerState`, `SetWLANPowerStateEx` | off, on. The plain one refuses to switch on off the dock below 25% (12% with the large battery), unless the user turned that rule off; `Ex` never refuses | `0x2004`-`0x2006` |
| `SetRegisterCode` | keeps ten letters and never looks at them | |

**For ours:** the audio calls are nine bytes read, one changed, all written
back: microphone gain, automatic gain, an unnamed third, then bass, treble and
3D. Two calls answer with made-up numbers (the Bluetooth versions); ours can
give the radio's own.
