@call "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul
set K=%USERPROFILE%\rp-wintest\wdk\k\c\Include
rc /nologo axim.rc || exit /b 1
cl /nologo /EHsc /W3 /MT /O2 /DUNICODE /D_UNICODE check.cpp axim.res ole32.lib oleaut32.lib propsys.lib user32.lib portabledeviceguids.lib /Fe:check.exe || exit /b 2
cl /nologo /EHsc /W3 /MT /O2 /LD /DUNICODE /D_UNICODE /I%K%\wdf\umdf\1.11 /I%K%\10.0.26100.0\um driver.cpp axim.res ole32.lib oleaut32.lib propsys.lib user32.lib portabledeviceguids.lib runtimeobject.lib /Fe:rpaxim.dll /link /DEF:driver.def || exit /b 3
check.exe
