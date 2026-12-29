@rem Builds the filter and runs its check. Needs Visual Studio's C++ tools and
@rem the driver kit's headers; KIT names the folder holding its Include and bin.
@if "%KIT%"=="" set KIT=%USERPROFILE%\rp-wintest\wdk\k\c
@if "%INF2CAT%"=="" for /f "delims=" %%i in ('dir /s /b "%KIT%\..\Inf2Cat.exe"') do set INF2CAT=%%i
@if not defined VCINSTALLDIR call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul
cd /d "%~dp0"
if not exist out mkdir out
set F=/nologo /EHsc /W4 /WX /wd4100 /wd4505 /MT /O2 /guard:cf /DUNICODE /D_UNICODE /Fo:out\ /I"%KIT%\Include\wdf\umdf\1.11" /I"%KIT%\Include\10.0.26100.0\um"
set L=ole32.lib oleaut32.lib propsys.lib user32.lib portabledeviceguids.lib
rc /nologo /fo out\icons.res icons.rc || exit /b 1
cl %F% /LD filter.cpp out\icons.res %L% runtimeobject.lib /Fe:out\LegacySyncIcons.dll /link /DEF:filter.def /Brepro /guard:cf /DYNAMICBASE /NXCOMPAT || exit /b 2
cl %F% /wd4458 /wd4456 /wd4457 /wd4389 /wd4018 /DAXIM_PLAIN check.cpp %L% /Fe:out\check.exe || exit /b 3
pushd out && (.\check.exe || (popd & exit /b 4)) && popd
@rem The package LegacySync carries: pkg\, its catalog not signed yet (each PC
@rem signs it for itself, setup.ps1).
if not exist pkg mkdir pkg
copy /y out\LegacySyncIcons.dll pkg >nul && copy /y legacysyncicons.inf pkg >nul && copy /y ..\..\..\assets\device\pda.ico pkg >nul || exit /b 5
del /q pkg\legacysyncicons.cat 2>nul
"%INF2CAT%" /driver:pkg /os:10_X64 /uselocaltime || exit /b 6
