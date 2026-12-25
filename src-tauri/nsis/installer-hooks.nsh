; Canvas Bridge PS - NSIS Installer Hooks
; 1) 默认安装路径优先设为 D:\Canvas Bridge PS（若本机存在 D 盘且用户未通过 /D= 或历史安装指定其他路径）
; 2) 安装完成后在安装目录下预建 AppData（软件数据）与 Images（图片缓存与备份）两个独立目录

!define MUI_CUSTOMFUNCTION_GUIINIT CanvasBridgeSetDefaultInstDir

Function CanvasBridgeSetDefaultInstDir
  ; 此文件在 installer.nsi 顶部被 !include，此时仅使用内置变量 $INSTDIR / $LOCALAPPDATA
  ; 若用户传了 /D= 或已存在旧安装目录，$INSTDIR 已被 .onInit 改为对应路径，不会命中下方默认路径
  ${If} $INSTDIR == "$LOCALAPPDATA\Canvas Bridge PS"
    IfFileExists "D:\*.*" 0 +2
      StrCpy $INSTDIR "D:\Canvas Bridge PS"
  ${EndIf}
FunctionEnd

!macro NSIS_HOOK_PREINSTALL
  ; 静默安装模式下不走 GUIINIT，同样应用 D 盘默认路径策略
  ${If} ${Silent}
  ${AndIf} $INSTDIR == "$LOCALAPPDATA\Canvas Bridge PS"
    IfFileExists "D:\*.*" 0 +2
      StrCpy $INSTDIR "D:\Canvas Bridge PS"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  CreateDirectory "$INSTDIR\AppData"
  CreateDirectory "$INSTDIR\Images"
!macroend
