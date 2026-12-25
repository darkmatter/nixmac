{
  pkgs,
  lib,
  config,
  ...
}:
let
  playwright-driver-browsers = pkgs.playwright-driver.browsers;
  # Headless Chromium in CI containers (ARC pods) has no /etc/fonts and no
  # system fonts, so fontconfig fails with "Cannot load default config file"
  # and every glyph rasterizes to nothing — Creevey PR screenshots come out
  # textless. Point fontconfig at a nix-provided config + font set instead.
  playwright-fonts-conf = pkgs.makeFontsConf {
    fontDirectories = [
      pkgs.dejavu_fonts
      pkgs.liberation_ttf
      pkgs.noto-fonts-color-emoji
    ];
  };
  xcodeSwiftPathHook = ''
    host_xcode_developer_dir="$(env -u DEVELOPER_DIR -u SDKROOT /usr/bin/xcode-select -p 2>/dev/null || true)"
    if [ -z "$host_xcode_developer_dir" ]; then
      host_xcode_developer_dir="/Applications/Xcode.app/Contents/Developer"
    fi

    if [ -x "$host_xcode_developer_dir/Toolchains/XcodeDefault.xctoolchain/usr/bin/swift" ]; then
      export DEVELOPER_DIR="$host_xcode_developer_dir"
      swift_toolchain_bin="$host_xcode_developer_dir/Toolchains/XcodeDefault.xctoolchain/usr/bin"
      SDKROOT="$(env -u SDKROOT DEVELOPER_DIR="$host_xcode_developer_dir" /usr/bin/xcrun --sdk macosx --show-sdk-path 2>/dev/null || true)"
      if [ -n "$SDKROOT" ]; then
        export SDKROOT
      fi
    elif [ -x /usr/bin/xcode-select ]; then
      developer_dir="$(/usr/bin/xcode-select -p 2>/dev/null || true)"
      swift_toolchain_bin="$developer_dir/Toolchains/XcodeDefault.xctoolchain/usr/bin"
    else
      swift_toolchain_bin=""
    fi

    if [ -n "$swift_toolchain_bin" ] && [ -x "$swift_toolchain_bin/swift" ]; then
      export PATH="$swift_toolchain_bin:$PATH"
    fi
    unset NIX_SWIFTFLAGS_COMPILE NIX_SWIFTFLAGS_LINK
  '';
in
lib.mkIf (!config.container.isBuilding) {
  # Dev-only packages (excluded from container builds by conditional import).
  packages = [
    # rustc/cargo/clippy/rustfmt/rust-analyzer come from languages.rust below
    # as matching-version components. Do not add nixpkgs copies here: mixing
    # toolchains made cargo compile deps with one rustc while clippy-driver
    # came from another (E0514 on CI).
    pkgs.cargo-watch
    pkgs.cargo-nextest
    # RustSec advisory scan over Cargo.lock: `cargo audit`.
    pkgs.cargo-audit
    pkgs.flyctl
    pkgs.age
    pkgs.sops
    pkgs.git
    pkgs.gh
    pkgs.libiconv
    pkgs.starship
    pkgs.nixfmt
    pkgs.uv
    pkgs.pyright
    pkgs.ruff
    pkgs.yq
    pkgs.playwright
    pkgs.oxfmt
    pkgs.oxlint
    # Python packages used in one-off scripts
    pkgs.python312Packages.requests
    pkgs.python312Packages.beautifulsoup4

    pkgs.process-compose
  ]
  ++ lib.optionals (pkgs.stdenv.isDarwin) [
    # `aws` for ops/scripts/release/upload-r2.sh, which runs on the macOS builder.
    pkgs.awscli2
    pkgs.apple-sdk_15
    pkgs.lldb
    pkgs.llvmPackages.bintools
    (pkgs.callPackage ./pkgs/tauri-wd.nix { })
    pkgs.tart
  ]
  ++ lib.optionals (builtins.getEnv "_PROFILE" == "development") [
    pkgs.starship
  ];

  # Dev-only languages/toolchains
  languages.swift.enable = pkgs.stdenv.isDarwin;
  languages.rust.enable = true;
  languages.rust.channel = "stable";
  languages.typescript.enable = true;
  languages.nix.enable = true;
  languages.python = {
    enable = true;
    version = "3.12";
  };

  # https://devenv.sh/basics/
  enterShell = ''
    echo "$(starship preset pure-preset)" > $DEVENV_STATE/starship.toml
    export STARSHIP_CONFIG=$DEVENV_STATE/starship.toml

    # Rust dev settings
    export RUST_BACKTRACE=1
    export RUST_LOG=info

    # Inherit locale settings from host environment
    export LANG=en_US.UTF-8
    export LC_ALL=en_US.UTF-8
    export LC_COLLATE=C

    # Indicate local development environment (for logging, etc.).
    # NIXMAC_ENV selects the committed profile, so it must be one of the names
    # apps/native/nixmac-profile.ts and src-tauri/build.rs accept.
    export NIXMAC_ENV=development
    export NIXMAC_VERSION=local-$(whoami)

    # eval "$(starship init $SHELL)"
  ''
  + lib.optionalString pkgs.stdenv.isDarwin ''
    ${xcodeSwiftPathHook}

    # For CodeLLDB
    export LLDB_BIN=$(which lldb)
    export DYLD_LIBRARY_PATH=${pkgs.lldb}/lib:$DYLD_LIBRARY_PATH

    # Cargo invokes the macOS linker with -liconv for proc-macro crates.
    # Expose nix libiconv so CI runners can link without relying on host paths.
    export LIBRARY_PATH=${pkgs.libiconv}/lib:''${LIBRARY_PATH:-}
    export RUSTFLAGS="-L native=${pkgs.libiconv}/lib ''${RUSTFLAGS:-}"
  ''
  + lib.optionalString pkgs.stdenv.isLinux ''
    export PLAYWRIGHT_BROWSERS_PATH=${pkgs.playwright-driver.browsers}
    export PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1
    export FONTCONFIG_FILE=${playwright-fonts-conf}

    export LD_LIBRARY_PATH=${
      lib.makeLibraryPath [
        pkgs.glib
        pkgs.nss
        pkgs.nspr
        pkgs.atk
        pkgs.at-spi2-atk
        pkgs.at-spi2-core
        pkgs.dbus
        pkgs.expat
        pkgs.libxkbcommon
        pkgs.pango
        pkgs.cairo
        pkgs.fontconfig
        pkgs.freetype
        pkgs.cups
        pkgs.libdrm
        pkgs.libgbm
        pkgs.alsa-lib
        pkgs.libxshmfence
        pkgs.gdk-pixbuf
        pkgs.gtk3
        pkgs.udev
        pkgs.xorg.libX11
        pkgs.xorg.libXcomposite
        pkgs.xorg.libXdamage
        pkgs.xorg.libXext
        pkgs.xorg.libXfixes
        pkgs.xorg.libXrandr
        pkgs.xorg.libxcb
      ]
    }:''${LD_LIBRARY_PATH:-}
  '';

  # https://devenv.sh/languages/
  # JS + Bun are needed for your `processes.*` commands.
  languages.javascript.enable = true;
  languages.javascript.bun.install.enable = true;
  languages.javascript.bun.enable = true;

  env.SOPS_KEYSERVICE = "tcp://100.116.189.36:5000";
  # Playwright launches resolve browsers from this registry. Revision-name
  # skew against the npm playwright version is reconciled at config load by
  # apps/native/scripts/align-playwright-browsers.ts.
  env.PLAYWRIGHT_BROWSERS_PATH = "${playwright-driver-browsers}";

  # https://devenv.sh/processes/
  # Use process-compose as the process manager for the TUI
  process.manager.implementation = "process-compose";

  processes.tauri = {
    cwd = "${config.devenv.root}/apps/native";
    exec = lib.optionalString pkgs.stdenv.isDarwin xcodeSwiftPathHook + ''
      exec "${config.devenv.root}/apps/native/src-tauri/scripts/tauri-dev.sh"
    '';
  };

  # processes.tauri

  # processes.server = {
  #   cwd = "${config.devenv.root}/apps/server";
  #   exec = "${pkgs.bun}/bin/bun run dev";
  # };

  processes.storybook = {
    cwd = "${config.devenv.root}/apps/native";
    exec = "${pkgs.bun}/bin/bun run storybook";
    process-compose = {
      is_foreground = true;
      disabled = true;
    };
  };

  # Build + Developer-ID-sign a local .app bundle (target/release/bundle/macos)
  # so the privileged sync helper (SMAppService) can register, then launch it.
  # Disabled by default like storybook; start it manually from the
  # process-compose TUI. `desktop:build:local` chains `sign:local-app`, which
  # signs with the SOPS team certificate via `sops exec-env`. This is a
  # production `tauri build` (static frontend) — no HMR; use `tauri dev` for that.
  processes.desktop-build-local = {
    cwd = "${config.devenv.root}/apps/native";
    exec = lib.optionalString pkgs.stdenv.isDarwin xcodeSwiftPathHook + ''
      "${pkgs.bun}/bin/bun" run desktop:build:local \
        && open "${config.devenv.root}/target/release/bundle/macos/nixmac.app"
    '';
    process-compose = {
      is_foreground = true;
      disabled = true;
    };
  };

  processes.test = {
    cwd = "${config.devenv.root}/apps/native";
    exec = "sops exec-env ${config.devenv.root}/ops/secrets/secrets.sops.json 'bun run test:watch'";
  };

  scripts.check = {
    description = "Run all checks";
    exec = "bun run check";
  };

  # Eval suite CLI, callable from anywhere in the repo without cd'ing into
  # apps/eval. `uv run --project` resolves (and auto-syncs) that project's
  # venv; the tools' own path defaults are script-relative, so the caller's
  # cwd doesn't matter.
  scripts.nixmac-eval = {
    description = "nixmac evaluation suite (run | grade | stats | report | all)";
    exec = ''exec ${pkgs.uv}/bin/uv run --project "${config.git.root}/apps/eval" nixmac-eval "$@"'';
  };

  # Formatting
  treefmt.enable = true;
  # treefmt.enable registers a devenv:treefmt:run task that formats the tree
  # on every shell entry (before = ["devenv:enterShell"]). That silently fixes
  # violations before anything can check them — CI's git-hooks job runs prek
  # inside `devenv shell`, so its treefmt hook could never fail. Detach the
  # task from shell entry; formatting happens at commit time via the hook, or
  # on demand with `treefmt`.
  tasks."devenv:treefmt:run".before = lib.mkForce [ ];
  treefmt.config = {
    # The commit hook runs treefmt repo-wide; enabling more formatters here
    # expands pre-commit cost and can surface unrelated formatting drift.
    programs.rustfmt.enable = true;
    programs.yamlfmt.enable = false;
    programs.mdformat.enable = true;
  };

  # Git hooks (pure Nix-native, no pre-commit)
  # Prefer treefmt to git-hooks when available
  git-hooks = {
    enable = true;

    # Run treefmt on commit
    hooks.treefmt.enable = true;
    # Pinned git-hooks.nix forces treefmt pass_filenames=true; override until
    # the pinned upstream default is false.
    hooks.treefmt.pass_filenames = lib.mkForce false;
    hooks.treefmt.packageOverrides.treefmt = config.treefmt.config.build.wrapper;

    hooks.shellcheck.enable = true;
    excludes = [
      "^.*\/?(\.git|\.direnv|\.devenv|\.vscode|\.idea|\.DS_Store|\.env|\.envrc|\.github).*$"
    ];
  };
}
