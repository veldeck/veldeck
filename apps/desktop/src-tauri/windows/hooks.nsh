!macro NSIS_HOOK_PREUNINSTALL
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 \
    "是否同时彻底清除 Veldeck 的所有本地数据、数据库和加密密钥？$\r$\n$\r$\n• 选择“否”（推荐）：保留主机列表、管理员账号、加密 SSH 凭证库、Agent 身份私钥和 WAL 备份，下次重装可自动恢复；同时会安全吊销当前会话、临时注册码并清理 WebView2 缓存。$\r$\n• 选择“是”：覆写销毁所有密钥并永久删除全部本地数据（不可恢复）。" \
    /SD IDNO IDYES veldeck_purge_data

  nsExec::ExecToLog '"$INSTDIR\Veldeck.exe" --cleanup-on-uninstall keep'
  Goto veldeck_cleanup_done

  veldeck_purge_data:
  nsExec::ExecToLog '"$INSTDIR\Veldeck.exe" --cleanup-on-uninstall purge'

  veldeck_cleanup_done:
!macroend
