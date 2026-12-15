Option Explicit

Dim fso, shell, scriptDir, trayScript, cmd
Set fso = CreateObject("Scripting.FileSystemObject")
Set shell = CreateObject("WScript.Shell")

scriptDir = fso.GetParentFolderName(WScript.ScriptFullName)
trayScript = fso.BuildPath(scriptDir, "MediaStackTray.ps1")

cmd = "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File """ & trayScript & """ -AutoStartServices"

' WindowStyle 0 = Hidden (zero console flash), False = asynchronous
shell.Run cmd, 0, False

Set shell = Nothing
Set fso = Nothing
