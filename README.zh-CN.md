# agyq

在终端里一次查看多个 Antigravity CLI 账号的最近额度，对比 5 小时和每周用量、重置时间，并识别当前登录的账号。

[English](README.md) | 中文

![三个模拟账号的额度、重置时间和周用量进度提示](docs/demo/agyq.png)

## 快速开始

在 macOS 或 Linux 上登录 Antigravity CLI（`agy`），然后执行以下命令。

```sh
brew install iTofu/tap/agyq
agyq setup
agyq add
```

新开一个 `agy` 会话，照常使用。AGY 通过[状态栏](https://antigravity.google/docs/cli/statusline/)发来包含邮箱和额度的数据后，在另一个终端运行 `agyq` 即可查看。每次登录新账号后执行一次 `agyq add`。状态栏只需接入一次。

从源码安装需要 Rust 1.80 或更高版本。在仓库根目录执行 `cargo install --locked --path .`，将 Cargo 的可执行文件目录加入 `PATH`，然后执行上面的接入和登记步骤。

## 命令

| 命令 | 作用 |
| --- | --- |
| `agyq` 或 `agyq list` | 查看已登记账号的已用额度 |
| `agyq --remaining` | 查看剩余额度 |
| `agyq --offline` | 跳过登录检查，可与 `--remaining` 组合使用 |
| `agyq add` | 登记 `agy login --status` 返回的当前账号 |
| `agyq add alex@example.com` | 离线登记邮箱，下次收到该账号的状态栏数据时开始记录 |
| `agyq rm 1` 或 `agyq rm alex@example.com` | 确认后删除单个账号及其快照，其余账号自动连续编号 |
| `agyq purge` | 确认后清除所有登记、额度快照及登录状态缓存。账号列表损坏时也可以执行 |
| `agyq setup --dry-run` | 预览状态栏配置变更 |
| `agyq setup --remove` | 恢复原来的状态栏，也支持 `--dry-run` |

## 如何读懂额度

- **ACTIVE** 表示 AGY 报告的当前登录账号。额度会立即显示。需要核对登录状态时，标记会在 AGY 返回结果后补上，通常只需几秒。登录状态最多缓存 5 分钟。请在 AGY 中登录和切换账号。
- **updated** 表示本地快照的记录时间。查看列表时读取已有快照。其他账号的额度可能要等到你在这台设备上再次使用它时才会更新。
- **窗口到期后**，Gemini 和 Claude/GPT 的百分比额度暂按已用 0%（剩余 100%）显示，直到收到下一次真实读数。这个推算适合单机使用。在其他设备上产生的用量可能导致偏差。原快照和采集时间都会保留。
- **ahead of pace** 表示每周窗口开始至少 24 小时后，采集时已用比例超出当时的时间进度至少 15 个百分点。
- **Waiting** 表示还在等待首次采集。请检查登记邮箱、AGY 状态栏开关，以及 CLI 是否提供 `email` 和 `quota` 字段。

## 接入方式与隐私

`agyq setup` 更新 `~/.gemini/antigravity-cli/settings.json`，并在同一目录创建仅当前用户可读写的 `agyq-statusline.sh`。有自定义状态栏时，脚本会把原始输入传给原命令，并保留它的输出。使用内置状态栏时，脚本会请求同时显示内置状态栏。移动程序后可以重新执行接入命令。遇到配置冲突、符号链接或已禁用的状态栏时，接入会停止。

如果已有脚本将数据传给 `agyq capture`，可跳过接入步骤。采集器从标准输入读取 JSON，随 AGY 状态栏触发，无需常驻进程或主动轮询额度。它只记录已登记账号的邮箱、订阅等级（如有）、额度、重置时间和采集时间。原有状态栏命令保存在本地脚本中，供卸载时恢复。卸载时会保留后来修改的间距和显示设置。如果你替换了状态栏命令，agyq 会停止操作以保护新命令。

| 系统 | 账号列表 | 额度快照及登录状态缓存 |
| --- | --- | --- |
| macOS | `~/Library/Application Support/agyq/` | `~/Library/Caches/agyq/` |
| Linux | `$XDG_DATA_HOME/agyq/`，默认 `~/.local/share/agyq/` | `$XDG_CACHE_HOME/agyq/`，默认 `~/.cache/agyq/` |

文件包含明文个人信息，请在分享截图前遮盖邮箱。登录检查通过文件元数据判断缓存是否失效，随后按需调用 `agy login --status` 确认身份。程序优先在 `PATH` 的绝对路径中查找 `agy`，找不到时使用 `~/.local/bin/agy`。使用 `--offline` 时只读取本地缓存。

## 升级与卸载

升级时执行以下命令。

```sh
brew upgrade agyq
agyq setup
```

卸载时，如需清除本地账号数据，先执行 `agyq purge`。然后恢复原状态栏并卸载程序。

```sh
agyq setup --remove
brew uninstall agyq
```

通过 Cargo 安装时，最后一步改用 `cargo uninstall agyq`。

## 致谢

agyq 是独立开发的项目。多账号额度视图的布局灵感来自 [claude-swap](https://github.com/realiti4/claude-swap) 的 `cswap list` 命令。

[参与开发](CONTRIBUTING.md) · [更新日志](CHANGELOG.md) · [MIT 许可证](LICENSE)
