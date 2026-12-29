@call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul 2>&1
cd /d "%~dp0"
set K=%USERPROFILE%\rp-wintest\wdk\k\c
rc /nologo axim.rc || exit /b 1
cl /nologo /EHsc /W3 /MT /O2 /LD /DAXIM_PLAIN /DAXIM_THREE /DAXIM_PICTURES /DUNICODE /D_UNICODE /I%K%\Include\wdf\umdf\1.11 /I%K%\Include\10.0.26100.0\um driver.cpp axim.res ole32.lib oleaut32.lib propsys.lib user32.lib portabledeviceguids.lib runtimeobject.lib /Fe:rpaxim.dll /link /DEF:driver.def || exit /b 3
copy /y rpaxim.dll pkg >nul & copy /y rpaxim.inf pkg >nul
del /q pkg\rpaxim.cat 2>nul
%K%\bin\10.0.26100.0\x86\Inf2Cat.exe /driver:pkg /os:10_X64 /uselocaltime
dumpbin /nologo /dependents "%1" | findstr /i dll
