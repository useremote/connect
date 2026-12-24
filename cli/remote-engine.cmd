@echo off
rem The folder is found in a subroutine: %~dp0 is the current folder when a quoted "remote-engine" comes from PATH.
setlocal
call :folder
"%REMOTE_ENGINE_DIR%\remote-engine.exe" %*
exit /b %errorlevel%
:folder
for %%I in ("%~dp0..") do set "REMOTE_ENGINE_DIR=%%~fI"
exit /b
