@echo off
rem Sprachumfang von cmd: Variablen, Schleifen, Sprungmarken, Umleitungen
setlocal enabledelayedexpansion
set "NAME=Hallo Welt"
echo 1:%NAME:Welt=Nocta% %NAME:~-4% %1 %~2 [%*]
echo 2:%~n0%~x0
if /i "%NAME%"=="hallo welt" (echo 3:gleich) else echo 3:falsch
if not defined FEHLT (
    echo 4:a & echo 4:b
) else (
    echo 4:falsch
)
set n=0
for %%i in (rot "gr un" blau) do (
    set /a n+=1
    echo 5:!n! %%~i %n%
)
for /l %%i in (10,-5,0) do echo 6:%%i
for /f "tokens=1,3* delims=;" %%a in ("x;y;z;rest;ende") do echo 7:%%a %%b %%c
for /f "usebackq tokens=2" %%a in (`echo eins zwei drei`) do echo 8:%%a
call :unter "drei vier" fuenf
echo 9:zurueck %errorlevel%
echo eins>"%TEMP%\a b.txt"
echo zwei>>"%TEMP%\a b.txt"
type "%TEMP%\a b.txt"
for /f %%l in ('type "%TEMP%\a b.txt" ^| find /c "e"') do echo 10:%%l Zeilen mit e
dir /b "%TEMP%\*.txt"
nichtda 2>nul || echo 11:nicht gefunden %errorlevel% !errorlevel!
(echo c & echo a & echo b) | sort
set /a "x=(7+3)*2, y=x%%6"
echo 12:%x% %y%
md "%TEMP%\t\u" && copy "%TEMP%\a b.txt" "%TEMP%\t\u\kopie.txt" >nul && if exist "%TEMP%\t\u\kopie.txt" echo 13:kopiert
pushd "%TEMP%\t" & echo 14:%CD% & cd u
for /r %%f in (*.txt) do echo 15:%%~nxf %%~zf
popd
rd /s /q "%TEMP%\t"
if not exist "%TEMP%\t" echo 16:weg
echo 17:^<^>^& "a & b" 100%%
echo.
goto weiter
echo falsch
:unter
setlocal
set NAME=innen
echo 18:%0 %~1 %2 !NAME!
shift
echo 19:%1
exit /b 7
:weiter
echo 20:%NAME%
endlocal & set RAUS=%NAME%
echo 21:%RAUS% [%NAME%]
goto #weg# 2>nul || echo 22:Rest & exit /b 42
echo falsch
