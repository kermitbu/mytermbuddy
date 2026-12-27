; MyTermBuddy 的 NSIS 安装器钩子。
;
; 资源管理器右键集成由应用写入 HKCU（见 src/shell_integration.rs）：
;   HKCU\Software\Classes\Directory\shell\MyTermBuddy
;   HKCU\Software\Classes\Directory\Background\shell\MyTermBuddy
; Tauri 的默认卸载流程只清自己的安装目录、开始菜单与卸载项，不会碰这两个键；
; 若不处理，卸载后资源管理器里会留下指向已删除 exe 的失效菜单项。
;
; 只定义 POSTUNINSTALL：
; - 升级（覆盖安装）走安装流程，不执行卸载宏，用户已启用的集成保持有效；
; - 键不存在时 DeleteRegKey 不报错，从未启用过集成的用户卸载同样安全；
; - DeleteRegKey 递归删除，`command` 子键与菜单文字、图标一并清掉。
!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey HKCU "Software\Classes\Directory\shell\MyTermBuddy"
  DeleteRegKey HKCU "Software\Classes\Directory\Background\shell\MyTermBuddy"
!macroend
