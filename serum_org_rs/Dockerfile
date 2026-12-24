# serum-org 构建环境
# 全部工具链封装在容器内，宿主机不安装 Rust / mingw / 任何编译器
FROM rust:bookworm

# mingw-w64：交叉编译到 Windows x86_64
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      gcc-mingw-w64-x86-64 \
      binutils-mingw-w64-x86-64 \
 && rm -rf /var/lib/apt/lists/*

# 添加 Windows 目标
RUN rustup target add x86_64-pc-windows-gnu

# 缓存依赖层（Cargo.toml 不变时复用）
WORKDIR /src

ENV CARGO_NET_GIT_FETCH_WITH_CLI=true
ENV CARGO_TERM_COLOR=always

CMD ["cargo", "build", "--release", "--target", "x86_64-pc-windows-gnu"]