# StickyTodo

Giấy nhớ todo cho Windows 11, viết bằng Rust với Win32 và Direct2D. Bật máy vào ngày có việc thì giấy nhớ hiện trên desktop với việc của hôm đó. Ngày không có việc thì app chạy ẩn. Bấm icon giấy nhớ ở khay hệ thống (mũi tên ^ cạnh đồng hồ) để gọi giấy nhớ lên, kể cả khi nó bị cửa sổ khác che.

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

## Giấy phép font

Chữ viết tay dùng font [Patrick Hand](https://fonts.google.com/specimen/Patrick+Hand), giấy phép SIL Open Font License 1.1 (`assets/OFL.txt`).
