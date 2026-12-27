---
title: 安装 Heron
description: 在 Windows、macOS 或 Linux 上下载并启动 Heron。
vstTrademark: true
asioTrademark: true
---

# 安装 Heron

Heron 会为每个带标签的发布版本提供 Windows、macOS 与 Linux 安装包。

## 下载发布版本

1. 打开 [Heron 发布页面](https://github.com/minori-live/heron/releases)。
2. 选择最新的发布版本并展开 **Assets**。
3. 下载以 `Heron-Native-` 开头、适合你系统的文件：
   - **Windows x64：** `.exe`
   - **macOS（Apple 芯片或 Intel）：** 通用 `.dmg`
   - **Linux x64 或 arm64：** `.AppImage`

::: tip 没有可用的发布版本？
Heron 仍处于实验阶段。如果发布页面还没有可用的安装包，可以按照
[开发环境指南](https://github.com/minori-live/heron/blob/main/agents/docs/environment.md)
从源码构建。该流程面向贡献者。
:::

## Windows

运行下载的安装程序。Windows 音频构建包含 ASIO® 支持。要进行低延迟工作，
请在打开 Heron 前安装音频接口厂商提供的 64 位 ASIO 驱动。

如果 Windows 提示无法识别的应用，请在继续前确认下载来自官方仓库。

## macOS

Heron 要求 macOS 14.2 或更新版本，支持 Apple 芯片和 Intel Mac。

打开下载的 `.dmg`，将 `Heron Native.app` 拖入“应用程序”。首次启动可能需要在
**系统设置 → 隐私与安全性** 中确认，对于实验性或未签名的构建尤其如此。

当 macOS 请求麦克风权限时请允许；Heron 需要该权限才能从音频输入录音。

### Nix

在启用 [Nix](https://nixos.org/download/) flakes 的情况下：

```sh
nix run github:minori-live/heron
```

安装到用户 profile：

```sh
nix profile install github:minori-live/heron
```

在 macOS 上使用 [nix-darwin](https://github.com/LnL7/nix-darwin) 时，导入 flake
模块并启用：

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.nix-darwin.url = "github:LnL7/nix-darwin";
  inputs.nix-darwin.inputs.nixpkgs.follows = "nixpkgs";
  inputs.heron.url = "github:minori-live/heron";

  outputs = { nix-darwin, heron, ... }: {
    darwinConfigurations.example = nix-darwin.lib.darwinSystem {
      system = "aarch64-darwin";
      modules = [
        heron.darwinModules.heron
        { programs.heron.enable = true; }
      ];
    };
  };
}
```

Intel Mac 请把 `system` 设为 `x86_64-darwin`，并把该配置的 nixpkgs 固定到
`github:NixOS/nixpkgs/nixpkgs-26.05-darwin`。nixos-unstable 已不再能为 Intel Mac
求值；26.05 是仍包含该工具链的最后一个 nixpkgs 版本。执行 `darwin-rebuild switch`
后，`heron` 会出现在 `PATH` 中，nix-darwin 会把 `Heron Native.app` 复制到
`/Applications/Nix Apps`。Linux 上使用的 home-manager 模块在 macOS 上同样可用：

```nix
{
  imports = [ inputs.heron.homeManagerModules.heron ];
  programs.heron.enable = true;
}
```

若启用了 home-manager 的 Darwin 应用链接，它会把 `Heron Native.app` 链接到用户的
“应用程序”目录。该 flake 会从所选源码版本构建 `aarch64-darwin` 与
`x86_64-darwin`。与 NixOS 一样，内置 VST 3 插件位于应用包内；此模块不会安装
Audio Unit。要升级，请更新 Heron 输入并执行 `darwin-rebuild switch`，或更新 Nix profile 或 home-manager 配置。源码构建与依赖
固定方式见
[Nix 分发说明](https://github.com/minori-live/heron/blob/main/agents/docs/nix-distribution.md)。

## Linux

### Nix

在启用 [Nix](https://nixos.org/download/) flakes 的情况下：

```sh
nix run github:minori-live/heron
```

安装到用户 profile：

```sh
nix profile install github:minori-live/heron
```

在 NixOS 中导入 flake 模块并启用：

```nix
{
  inputs.heron.url = "github:minori-live/heron";

  outputs = { nixpkgs, heron, ... }: {
    nixosConfigurations.example = nixpkgs.lib.nixosSystem {
      modules = [
        heron.nixosModules.heron
        { programs.heron.enable = true; }
      ];
    };
  };
}
```

使用 home-manager：

```nix
{
  imports = [ inputs.heron.homeManagerModules.heron ];
  programs.heron.enable = true;
}
```

该 flake 会从所选版本的 Heron 源码构建 `x86_64-linux` 与 `aarch64-linux`
软件包（macOS 见上文）。使用发布标签（`github:minori-live/heron/vX.Y.Z`）或精确提交来选择
特定版本；默认地址使用默认分支。构建使用锁定的依赖，无需等待 Heron AppImage
发布。请通过 Nix profile 更新，或更新 Heron 输入并重新构建 NixOS 或
home-manager 配置。源码构建与依赖固定方式见
[Nix 分发说明](https://github.com/minori-live/heron/blob/main/agents/docs/nix-distribution.md)。

### AppImage

为 AppImage 添加可执行权限，然后运行：

```sh
chmod +x Heron-Native-*.AppImage
./Heron-Native-*.AppImage
```

可用的设备取决于你的桌面音频配置。请确保运行 Heron 的用户可以访问所选设备。

## 首次启动

先选择界面语言、主题和崩溃报告偏好。点击**继续**，或在开启崩溃报告后选择**保存并重启**。在欢迎界面新建 Studio 工程或 Live 文档，也可以打开已有文件。

继续阅读[第一个工程](first-project.md)。
