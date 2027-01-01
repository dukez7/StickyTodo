<p align="center"><img src="assets/icon.png" width="96" alt="Icon StickyTodo: giấy nhớ vàng có dấu tick"></p>

<h1 align="center">StickyTodo</h1>

<p align="center">
  <a href="https://github.com/dukez7/StickyTodo/releases/latest"><img src="https://img.shields.io/github/v/release/dukez7/StickyTodo?label=release&color=6B5500" alt="Bản phát hành mới nhất"></a>
  <a href="https://github.com/dukez7/StickyTodo/releases"><img src="https://img.shields.io/github/downloads/dukez7/StickyTodo/total?label=downloads&color=6B5500" alt="Số lượt tải"></a>
  <img src="https://img.shields.io/badge/Windows-11_x64-0078D4" alt="Windows 11 x64">
  <img src="https://img.shields.io/badge/Rust-2024-B7410E?logo=rust" alt="Rust 2024">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2E7D32" alt="Giấy phép MIT"></a>
</p>

Giấy nhớ todo cho Windows 11, viết bằng Rust với Win32 và Direct2D. Bật máy vào ngày có việc thì giấy nhớ hiện trên desktop với việc của hôm đó. Ngày không có việc thì app chạy ẩn. Bấm icon giấy nhớ ở khay hệ thống (mũi tên ^ cạnh đồng hồ) để gọi giấy nhớ lên, kể cả khi nó bị cửa sổ khác che.

![Ba cửa sổ StickyTodo: danh sách việc có các bước và khối lệnh, lịch tháng, bảng Cài đặt màu xanh dương](assets/demo.png)

Màu giấy, màu chữ, cỡ chữ và độ đậm cửa sổ chỉnh trong menu "…", mục "Cài đặt".

## Tải về

1. Tải file zip ở trang [Releases](https://github.com/dukez7/StickyTodo/releases/latest) và giải nén vào thư mục bạn định để lâu dài.
2. Chạy `StickyTodo.exe`. Từ lần đăng nhập sau, app tự chạy cùng Windows. Không muốn vậy thì bỏ tick "Chạy cùng Windows" trong menu "…".

Nếu dời thư mục, mở lại app một lần để Windows nhận chỗ mới.

File exe chưa ký số nên Windows có thể cảnh báo ở lần chạy đầu. Nếu không yên tâm, bạn tự build từ mã nguồn theo phần dưới.

## Việc nhiều bước

Dán danh sách Markdown vào ô Chi tiết. Mỗi dòng `- [ ]` là một bước, phần bên dưới là ghi chú của bước đó:

````markdown
- [ ] Tắt bot trên máy cũ
  Dùng delete, không dùng stop.
  ```
  pm2 delete my-bot && pm2 save --force
  ```
- [ ] Bật bot trên máy mới
````

Có sẵn file `.md` thì bấm icon nhập ở góc dưới bên phải, chọn file, tick các phần cần lấy rồi chọn ngày. Mỗi tiêu đề `##` có bước `- [ ]` thành một việc. App chỉ chép một lần, sửa file sau đó không đổi việc đã nhập.

Bấm tên việc để mở các bước, bấm một bước để xem ghi chú. Khối lệnh có icon để chép.

## Build

Cần [rustup](https://rustup.rs). Toolchain `stable-x86_64-pc-windows-gnullvm` khai báo trong `rust-toolchain.toml`, không cần Visual C++.

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File install.ps1
```

`install.ps1` chép app vào `dist`, tạo shortcut trong Start Menu rồi mở app. App tự thêm mình vào danh sách khởi động cùng Windows; tắt bằng mục "Chạy cùng Windows" trong menu "…".

## Dữ liệu

Danh sách nằm ở `%LOCALAPPDATA%\StickyTodo\data.json`, dạng chữ thường, không mã hoá. Đừng lưu mật khẩu hay token trong đó.

## Giấy phép

Mã nguồn theo giấy phép [MIT](LICENSE).

Chữ viết tay dùng font [Patrick Hand](https://fonts.google.com/specimen/Patrick+Hand), giấy phép SIL Open Font License 1.1 (`assets/OFL.txt`).
