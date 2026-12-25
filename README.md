# swctl · 拓轩交换机命令行工具

通过 SSH 一次登录拓轩 KT-NOS 交换机，按顺序执行多条查询，分组显示结果后自动断开。适合现场核对管理 IP、VLAN、端口和链路聚合状态。

[下载](#下载) · [第一次连接](#第一次连接) · [多命令写法](#多命令写法) · [程序架构拓扑图](#程序架构拓扑图)

```sh
swctl "show ip int" "show vlan"
```

每条命令单独加引号，中间用空格隔开。下面是格式示例，地址和端口仅用于演示。

```text
=== show ip int ===
IP Address         I/F        I/F Status Type    Status    Roles
                              admin/oper
192.0.2.10/24      VLAN 1     UP/UP      Static  Valid   primary

=== show vlan ===
VID  VLAN Name        Untagged Ports              Tagged Ports                Type
1    default          gi1-8                                                  Default
```

## 程序架构拓扑图

以 `swctl "show ip int" "show vlan"` 为例，两条命令共用一个 OpenSSH 子进程和一条 SSH 连接。交换机返回第一条查询的结果并再次显示命令提示符后，swctl 才发送第二条。

```mermaid
flowchart TB
    subgraph local["操作电脑 · Windows / macOS / Linux"]
        args["命令行参数或标准输入"] --> parser
        config["当前目录 .env<br/>文件不存在时读取环境变量"] --> main
        subgraph rust["swctl · Rust 进程"]
            parser["commands.rs<br/>拆分并校验命令"] -->|有序命令列表| session
            main["main.rs<br/>加载配置并管理子进程"] -->|登录信息和超时设置| session
            reader["读取线程"] -->|消息通道| session["terminal.rs<br/>识别提示符、处理分页、逐条查询"]
        end
        main -.->|启动与关闭| ssh["系统 OpenSSH 客户端"]
        keys["known_hosts"] -.->|校验主机密钥| ssh
        session -->|写入子进程标准输入| ssh
        ssh -->|读取子进程标准输出| reader
        session -->|查询结果| out["标准输出 stdout"]
        session -->|执行失败| err["标准错误 stderr"]
    end
    subgraph device["拓轩交换机 · KT-NOS"]
        server["SSH 服务"] <--> cli["设备 CLI<br/>登录认证与命令执行"]
    end
    ssh <-->|SSH 加密连接 · 默认 TCP 22| server
```

- **登录**。OpenSSH 校验主机密钥并建立会话。swctl 等待设备 CLI 的 `Username:` 和 `Password:` 提示，再分别发送用户名和密码。密码不会出现在 SSH 命令行参数中。
- **查询**。swctl 根据设备回显决定何时翻页、输出结果或发送下一条命令，无需固定延时。遇到已识别的错误会停止本批查询，已输出的结果仍然保留。

## 下载

请选择操作电脑的系统和处理器架构。解压后保留程序、`.env.example` 和本说明。运行需要 OpenSSH 客户端，可用 `ssh -V` 检查，无需安装 Rust。

| 系统 | 下载 |
| --- | --- |
| Windows 10 / 11 · x64 | [swctl-windows-x64.zip](https://github.com/ikcv/swctl/releases/latest/download/swctl-windows-x64.zip) |
| macOS · Apple 芯片 | [swctl-macos-arm64.zip](https://github.com/ikcv/swctl/releases/latest/download/swctl-macos-arm64.zip) |
| macOS · Intel | [swctl-macos-x64.zip](https://github.com/ikcv/swctl/releases/latest/download/swctl-macos-x64.zip) |
| Linux · x86_64 | [swctl-linux-x64.zip](https://github.com/ikcv/swctl/releases/latest/download/swctl-linux-x64.zip) |
| Linux · ARM64 | [swctl-linux-arm64.zip](https://github.com/ikcv/swctl/releases/latest/download/swctl-linux-arm64.zip) |

[全部版本和校验值](https://github.com/ikcv/swctl/releases) · [最新 SHA256SUMS](https://github.com/ikcv/swctl/releases/latest/download/SHA256SUMS)

## 第一次连接

在解压目录里打开终端，每台设备使用一个独立的私有目录。

**1. 复制配置模板并填写连接信息**

Windows PowerShell

```powershell
Copy-Item .env.example .env
notepad .env
```

macOS / Linux

```sh
chmod +x ./swctl
cp .env.example .env
chmod 600 .env
nano .env
```

示例中的地址是文档示例地址。请换成实际管理地址和账号，在本地填写密码。

```dotenv
SW_HOST=192.0.2.10
SW_PORT=22
SW_USER=operator
SW_PASSWORD=
SW_TIMEOUT=30
```

| 变量 | 含义 |
| --- | --- |
| `SW_HOST` | 管理 IP 或主机名，必填 |
| `SW_PORT` | SSH 端口，默认 22 |
| `SW_USER` | 交换机本地用户名，必填 |
| `SW_PASSWORD` | CLI 登录密码，必填，可用成对的引号包住值，内部的 `#`、`$`、`=` 按原文读取 |
| `SW_TIMEOUT` | 登录阶段和每条查询各自的超时秒数，默认 30，可设 1 到 3600 |

**2. 核对主机密钥，再执行查询**

Windows PowerShell

```powershell
.\swctl.exe trust
.\swctl.exe "show ip int" "show vlan"
```

macOS / Linux

```sh
./swctl trust
./swctl "show ip int" "show vlan"
```

`trust` 会显示首次连接的 SSH 主机指纹。与可信记录核对一致后才接受，密钥会写入当前目录的 `known_hosts`。这一步不会发送交换机密码和查询命令。日常查询会严格校验主机密钥。若当前目录没有该文件，查询使用 OpenSSH 默认的主机记录。

**3. 像系统命令一样使用**

将可执行文件放入 PATH 中的目录，或将程序所在目录加入 PATH。进入目标设备的配置目录即可使用 `swctl`。未设置 PATH 时，请继续使用 `./swctl` 或 `.\swctl.exe`。

## 多命令写法

**分别加引号**，最适合手动输入。每个参数是一条完整的多词查询。

```sh
swctl "show ip int" "show vlan" "show int brief"
```

**用分号分隔**，分号要放在外层引号内，否则终端会把它当作本机命令分隔符。也支持中文分号 `；`。

```sh
swctl "show lag; show spanning-tree"
```

**直接粘贴多行**，空行会自动跳过。

```sh
swctl "show ip int

show vlan"
```

**从文件读取**，例如在 `checks.txt` 中每行写一条命令。

```sh
# macOS / Linux
swctl < checks.txt
```

```powershell
# Windows PowerShell
Get-Content .\checks.txt | .\swctl.exe
```

单条命令继续支持 `swctl show ip int` 和 `swctl "show ip int"`。单条输出没有标题，便于筛选或重定向。

## 执行和错误处理

```mermaid
flowchart LR
    A[读取当前目录配置] --> B[建立一次 SSH 连接]
    B --> C[识别 CLI 提示并登录]
    C --> D[执行下一条查询]
    D --> E{查询成功吗}
    E -->|是| F[输出本条结果]
    F --> G{还有查询吗}
    G -->|有| D
    G -->|无| H[断开连接]
    E -->|否| I[保留之前的结果并报告错误]
    I --> H
```

- 每批最多 64 条，每条最多 4096 字节。收到设备提示符后再发送下一条，支持常见分页提示。
- 正常结果写入标准输出，错误写入标准错误。遇到已识别的命令错误、超时或断线会停止并返回非零退出码。已经执行的命令不会回滚。
- 适用于 SSH 会话建立后由设备 CLI 再次提示 `Username:` 和 `Password:` 的拓轩 KT-NOS 交换机。程序通过系统 OpenSSH 直连，兼容旧设备的 `ssh-rsa` 主机密钥。Windows 版使用系统自带的 OpenSSH 路径。
- 工具原样发送命令，**不会限制为只读操作**。请使用合适权限的账号，只运行可信查询。暂不支持需要确认、切换提示符或多轮交互的配置流程。
- 每次从**当前工作目录**读取 `.env`，不向上查找。仅在该文件不存在时读取同名进程环境变量。密码在文件中以明文保存，应限制文件访问权限。不要上传 `.env`、`known_hosts` 或包含敏感信息的配置输出。

## 常见问题

| 现象 | 处理 |
| --- | --- |
| `Unknown command` | 先确认设备命令语法。部分拓轩固件用 `show ip int` 查管理 IP，用 `show int brief` 查物理端口。 |
| `Host key verification failed` | 核对当前目录和设备身份。新设备先执行 `swctl trust`。密钥变化时先请管理员核验。 |
| 找不到命令 | 切换到解压目录，使用 `.\swctl.exe` 或 `./swctl`，并确认 `ssh -V` 可用。 |
| 只想查看某一条的结果 | 单独运行该命令，不会添加分组标题。 |
| 多条命令中途停止 | 根据错误序号单独检查失败的命令，确认已执行的结果后再继续。 |

## 从源码构建

仅依赖 Rust 标准库。安装 Rust 稳定版后，在仓库根目录执行以下命令。

```sh
cargo test --locked
cargo build --release --locked
```

生成的文件位于 `target/release/`。`build.sh` 用于在 Apple 芯片的 Mac 上打包五个平台版本，需提前安装对应的 Rust 编译目标、LLVM-MinGW、zip 和 unzip，并将 `MINGW_BIN` 指向 LLVM-MinGW 的 bin 目录。
