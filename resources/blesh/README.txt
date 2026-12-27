MyTermBuddy 内置 Shell 增强资源：blesh (ble.sh) 0.4.0-devel3
=========================================================
本目录是 blesh 发行包的完整内容（ble.sh + lib/ + keymap/ + contrib/），
由 MyTermBuddy 打包进安装包的 resources，供「Shell 增强」功能自动 source。

来源：https://github.com/akinomyoga/ble.sh/releases/download/v0.4.0-devel3/ble-0.4.0-devel3.tar.xz
许可：BSD-3-Clause（见 blesh 源码仓库）

启用方式：设置页/右键菜单勾选「Shell 增强 (ble.sh)」后，新建的 Git Bash 会话
会在 PTY 首帧输出后自动执行 `source <此目录>/ble.sh`；已开启的 Git Bash 会话
勾选时即时执行。请勿删除本目录下的 ble.sh 与 lib/。

运行时路径探测顺序：
  1. <resource_dir>/resources/blesh/ble.sh
  2. <resource_dir>/blesh/ble.sh
  3. ~/.local/share/blesh/ble.sh、~/blesh/ble.sh
  4. 工程源码 resources/blesh/ble.sh（仅开发态兜底）
  5. /usr/local/share/blesh/ble.sh
