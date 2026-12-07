# FU Native AI

Phần mềm viết bằng **Rust**, chạy trên **Windows và macOS** (cả Linux). Các chức năng chính:

0. **Bộ văn phòng cơ bản có AI**: **Soạn thảo** (kiểu Word), **Bảng tính** (kiểu Excel), **Trình chiếu** (kiểu PowerPoint). Mở và lưu được tệp `.docx`, `.xlsx`, `.pptx` của Microsoft Office, xuất PDF (cần LibreOffice hoặc MS Office).

1. **Định dạng văn bản Word (.docx) tự động** theo thể thức của **Nghị định 30/2020/NĐ-CP** (Phụ lục I).
2. **Trợ lý AI chạy ngay trên máy**: **nhúng sẵn llama.cpp** (chỉ cần tải tệp model .gguf: Qwen, Gemma, DeepSeek…, không cần cài gì thêm) hoặc kết nối Ollama / llama-server / LM Studio. AI giúp ra lệnh định dạng bằng lời, nhận diện cấu trúc, soát chính tả, đọc chữ bản scan (model có thị giác) và hỏi đáp. Văn bản **không gửi ra Internet**.
3. **Bộ công cụ PDF**:
   - **Sửa chữ trực tiếp** (bấm vào dòng chữ để sửa nội dung, cỡ chữ; giữ phông gốc nếu đủ ký tự), **tìm & thay** toàn tài liệu, **thêm chữ**.
   - **Xóa thật thông tin nhạy cảm (redact)**: chữ bị gỡ khỏi luồng nội dung, điểm ảnh trong vùng bị tô đen ngay trong dữ liệu ảnh, chú thích trong vùng bị gỡ — không thể chép/tìm lại.
   - **Ký số** chuẩn PAdES/CMS SHA-256: bằng tệp .pfx/.p12, **USB token / chứng thư trong máy Windows** (Viettel-CA, VNPT-CA, BKAV-CA, FPT-CA…), Keychain macOS; ô chữ ký hiển thị kèm ảnh con dấu; dấu thời gian TSA; **ký nhiều người lần lượt** (cập nhật tăng dần, không làm hỏng chữ ký trước); kiểm tra chữ ký.
   - **OCR** bản scan tiếng Việt: tạo **PDF tìm kiếm & chép chữ được** (lớp chữ ẩn đúng vị trí) hoặc xuất **Word** để định dạng NĐ30 tiếp.
   - Gộp (**giữ mục lục/bookmark và biểu mẫu**), tách, trích, xóa, xoay, sắp xếp trang bằng kéo thả có ảnh thu nhỏ, chèn trang trắng; hình mờ; đánh số trang; chèn ảnh chữ ký/con dấu; metadata; mật khẩu AES-128; nén; trích văn bản; xuất trang thành ảnh; ảnh → PDF; Word → PDF.
4. **Tự động hóa kiểu n8n**: kéo-thả các khối thành quy trình (OCR → trích số ký hiệu → đổi tên → lưu → ghi sổ…), chạy khi có tệp mới trong thư mục, theo giờ hẹn, hoặc bằng tay. **AI dựng quy trình từ một câu mô tả**, và **trợ lý ra lệnh** thực hiện việc bằng lời sau khi bạn duyệt kế hoạch.
5. Mở được cả **.doc, .rtf, .odt** (tự chuyển sang .docx).

| Định dạng Word | Công cụ PDF |
|---|---|
| ![](docs/ui-word.png) | ![](docs/ui-pdf.png) |
| **Sửa PDF trực quan** | **Trợ lý AI** |
| ![](docs/ui-editor.png) | ![](docs/ui-ai.png) |
| **Soạn thảo** | **Bảng tính** |
| ![](docs/ui-doc.png) | ![](docs/ui-sheet.png) |
| **Trình chiếu** | |
| ![](docs/ui-slides.png) | |
| **Tự động hóa** | **Trợ lý ra lệnh** |
| ![](docs/ui-flow.png) | ![](docs/ui-command.png) |

Giao diện có chế độ sáng/tối (bấm biểu tượng mặt trăng ở góc dưới thanh bên), dùng phông Be Vietnam Pro (giấy phép OFL) và bộ icon Phosphor (MIT).

![](docs/ui-dark.png)

Hình dưới là kết quả định dạng một tệp Word gốc bị lộn xộn (phông Arial cỡ 11, chưa có lề, chưa có đường kẻ, chưa đánh số trang):

![](docs/ket-qua-quyet-dinh-1.png)

---

## 1. Định dạng theo NĐ30 làm được gì

Chương trình đọc tệp .docx rồi **nhận diện từng thành phần thể thức** bằng bộ luật (không cần AI): Quốc hiệu, Tiêu ngữ, cơ quan chủ quản, cơ quan ban hành, số và ký hiệu, trích yếu "V/v" của công văn, địa danh và ngày tháng, tên loại văn bản, trích yếu, thẩm quyền ban hành, căn cứ, dòng "QUYẾT ĐỊNH:", Kính gửi, Phần, Chương, Mục, Điều, Khoản, Điểm, đề mục I., II., Nơi nhận, quyền hạn và chức vụ, họ tên người ký, bảng biểu. Sau đó chương trình áp dụng:

| Thành phần | Trình bày (mặc định, chỉnh được) |
|---|---|
| Khổ giấy, lề | A4; trên 20 mm, dưới 20 mm, trái 30 mm, phải 15 mm |
| Phông | Times New Roman, màu đen |
| Nội dung | Cỡ 14, căn đều, thụt đầu dòng 1,27 cm, cách đoạn 6 pt, giãn dòng 1,2 |
| Quốc hiệu | IN HOA, cỡ 13, đậm, căn giữa |
| Tiêu ngữ | Cỡ 14, đậm, có đường kẻ dài bằng dòng chữ |
| Tên cơ quan ban hành | IN HOA, cỡ 13, đậm, đường kẻ dài khoảng 2/5 dòng chữ |
| Cơ quan chủ quản | IN HOA, cỡ 13, không đậm |
| Số, ký hiệu | Cỡ 13, đứng |
| Địa danh, ngày tháng | Cỡ 14, nghiêng |
| Tên loại văn bản | IN HOA, cỡ 14, đậm, căn giữa |
| Trích yếu | Cỡ 14, đậm, có đường kẻ bên dưới; "V/v" của công văn cỡ 12 |
| Căn cứ | Cỡ 14, nghiêng |
| Điều | "Điều N." in đậm (cả dòng nếu là tên điều) |
| Nơi nhận | Chữ "Nơi nhận:" cỡ 12, nghiêng, đậm; danh sách cỡ 11 |
| Chức vụ, họ tên người ký | Cỡ 14, đậm; tự chừa khoảng trống để ký |
| Số trang | Ở đầu trang, giữa, cỡ 14, **không hiện ở trang thứ nhất** |

Ngoài ra chương trình còn tự làm những việc sau:

- **Chia lại cột bảng tiêu đề** để Quốc hiệu nằm trên một dòng, và bỏ viền của bảng tiêu đề và bảng chữ ký.
- Nếu Nơi nhận và chữ ký đang viết thành các đoạn liền nhau, chương trình **chuyển chúng thành bảng 2 cột không viền**: Nơi nhận bên trái, chữ ký bên phải, đúng vị trí theo NĐ30.
- **Kiểm tra thể thức** và báo các lỗi như thiếu Quốc hiệu, số và ký hiệu sai dạng, ngày dưới 10 thiếu số 0, tiêu ngữ viết sai, căn cứ thiếu dấu chấm phẩy, thiếu "Lưu: VT", số Điều không liên tục…
- **Chạy lại nhiều lần trên cùng một tệp không bị nhân đôi** đường kẻ.
- **Định dạng cả thư mục** .docx chỉ bằng một nút.
- Nếu chương trình nhận diện sai, bạn **sửa nhãn ngay trên giao diện** rồi định dạng lại.
- **Lưu và mở mẫu thông số** dạng JSON, để mỗi cơ quan dùng mẫu riêng của mình.

### Định dạng bằng lời (prompt)

Gõ yêu cầu vào ô "Yêu cầu định dạng bằng lời", ví dụ:

```
cỡ chữ 13; lề trái 35mm; giãn dòng 1.5; in nghiêng căn cứ;
đánh số trang ở chân trang bên phải; in đậm Điều 2;
in đậm các đoạn có chữ "chịu trách nhiệm thi hành"
```

Những câu thông dụng như trên được **hiểu ngay bằng bộ luật**, không cần AI. Các câu tự do hơn, ví dụ "chữ ký cách xa hơn một chút, tên loại to hơn", sẽ được gửi cho **model AI local**. Model trả về bản vá JSON, chương trình kiểm tra bản vá rồi mới áp dụng.

## 2. AI local (không bắt buộc)

Không có AI thì phần định dạng NĐ30 và công cụ PDF vẫn chạy đầy đủ.

**Cách 1 — AI nhúng sẵn (mặc định, không cần cài gì):** vào thẻ **Trợ lý AI local**, chọn "Nhúng sẵn", bấm **Tải** cạnh một model .gguf (Qwen 2.5 3B khuyên dùng, ~2,1 GB). Model được lưu trong thư mục cấu hình của ứng dụng và chạy bằng llama.cpp ngay trong phần mềm (Apple Silicon dùng GPU Metal). Đã có sẵn tệp .gguf thì bấm "Chọn tệp .gguf có sẵn…".

**Cách 2 — Ollama** (cần cho OCR bằng AI thị giác):

1. Cài Ollama từ <https://ollama.com/download>.
2. Mở FU Native AI, vào thẻ **Trợ lý AI local** và bấm **Kiểm tra kết nối**.
3. Bấm **Tải** cạnh model muốn dùng:

| Model | Dung lượng | Ghi chú |
|---|---|---|
| `qwen2.5:3b` | ~2 GB | Tiếng Việt tốt, nhanh. **Khuyên dùng** |
| `gemma3:4b` | ~3,3 GB | Của Google |
| `deepseek-r1:1.5b` | ~1,1 GB | Model suy luận, nhẹ (phần `<think>` được tự bỏ đi) |
| `qwen2.5:7b`, `deepseek-r1:7b` | ~4,7 GB | Chính xác hơn, cần RAM 16 GB |
| `gemma3:1b` | ~0,8 GB | Cho máy yếu |

Model có thị giác cho OCR: `qwen2.5vl:3b`, `gemma3:4b`.

**Cách 3 — llama-server:** chạy `llama-server -m model.gguf --port 8080`, rồi chọn "llama.cpp / LM Studio".

**Cách 4 — LM Studio:** bật Local Server, rồi nhập địa chỉ `http://127.0.0.1:1234`.

## 3. Cài đặt và build

### Dùng bản đóng gói sẵn
Đẩy một tag dạng `v0.1.0` lên GitHub. Workflow `.github/workflows/release.yml` sẽ tự build:

- `FU-Native-AI-windows-x64.zip`, gồm `FUNativeAI.exe`, `fuai-cli.exe` và `pdfium.dll`.
- `FU-Native-AI-macos-universal.dmg`, chạy được trên cả Apple Silicon và Intel.

> Trên macOS, ứng dụng chỉ được ký ad-hoc. Lần đầu mở, hãy **chuột phải → Open**, hoặc chạy lệnh `xattr -dr com.apple.quarantine "/Applications/FU Native AI.app"`.

### Tự build
Cần cài Rust trước (<https://rustup.rs>). Trên Windows cần thêm **Visual Studio Build Tools (C++)**; trên macOS cần **Xcode Command Line Tools**.

```bash
cargo run --release -p fuai-gui          # chạy giao diện
bash scripts/fetch-pdfium.sh               # (tuỳ chọn) bật ảnh thu nhỏ trang PDF khi chạy thử
bash scripts/build-macos.sh                # đóng gói .app + .dmg
powershell -File scripts\build-windows.ps1 # đóng gói .zip cho Windows
cargo test -p fuai-core                  # chạy kiểm thử
```

**Ảnh thu nhỏ trang PDF** dùng thư viện PDFium (mã nguồn mở, của Google Chrome). Thư viện được nạp lúc chạy. Nếu không có `pdfium.dll` hoặc `libpdfium.dylib` cạnh tệp chạy, mọi chức năng vẫn hoạt động, chỉ thiếu ảnh thu nhỏ.

**Chuyển Word sang PDF và mở tệp .doc** dùng Microsoft Word nếu máy có cài, nếu không thì dùng LibreOffice (miễn phí).

**OCR bằng Tesseract**: bản Windows đóng gói kèm Tesseract + dữ liệu tiếng Việt. Trên macOS: `brew install tesseract tesseract-lang`. Nếu thiếu dữ liệu tiếng Việt, ứng dụng có nút "Tải dữ liệu tiếng Việt".

**AI nhúng** biên dịch llama.cpp từ mã nguồn khi build (cần CMake và Clang; lần build đầu mất vài phút). Build không kèm AI nhúng: `cargo build --release --no-default-features -p fuai-core` (GUI vẫn dùng được Ollama).

## 3b. Bộ văn phòng

**Soạn thảo (Word)**
- Trang giấy A4 hiển thị gần đúng bản in, dùng phông có sẵn của máy (Times New Roman, Arial…).
- Định dạng thường dùng: đậm, nghiêng, gạch chân, gạch ngang, phông, cỡ chữ, màu chữ, tô nền. Kiểu đoạn (tiêu đề lớn, đề mục 1–3), căn lề, gạch đầu dòng/đánh số, thụt lề, giãn dòng, cách đoạn.
- Chèn bảng (thêm/xóa hàng cột, hàng tiêu đề), ảnh, ngắt trang. Tìm & thay. Khổ giấy, lề, khổ ngang.
- Hoàn tác/làm lại. Nút **NĐ30** chuẩn hóa toàn bộ thể thức bằng bộ máy định dạng NĐ30.
- **AI**: viết nội dung theo yêu cầu (công văn, thông báo, báo cáo…), viết lại đoạn đang chọn (sửa chính tả, trang trọng hơn, rút gọn, mở rộng, dịch). **Định dạng bằng lời** ("cỡ chữ 14, căn đều, giãn dòng 1,5, in đậm tiêu đề", "thể thức NĐ30") chạy được cả khi chưa có AI.

**Bảng tính (Excel)**
- Gõ thẳng vào ô, Enter/Tab, phím mũi tên, kéo chọn vùng, kéo mép cột đổi độ rộng, nhiều trang (đổi tên, thêm, xóa).
- **Công thức** kiểu Excel với hơn 60 hàm: SUM, AVERAGE, MIN, MAX, COUNT, COUNTA, COUNTIF(S), SUMIF(S), AVERAGEIF, IF, IFS, IFERROR, AND, OR, VLOOKUP, HLOOKUP, INDEX, MATCH, ROUND, RANK, SUMPRODUCT, CONCAT, TEXTJOIN, LEFT/RIGHT/MID, TODAY, DATE, YEAR… Có tham chiếu sang trang khác (`Trang2!A1`) và `$` cố định.
- Chép/dán (kể cả từ Excel thật), điền xuống (Ctrl+D) tự dịch công thức, chèn/xóa hàng cột tự sửa công thức, sắp xếp, Σ tự tính tổng.
- Định dạng: đậm, nghiêng, màu chữ, màu nền, viền, căn lề, xuống dòng, kiểu số (1.234 · 1.234,56 · % · ₫ · ngày dd/mm/yyyy). Số kiểu Việt (1.234,5) hay kiểu Anh (1,234.5) đều hiểu.
- Thanh trạng thái hiện Tổng, Trung bình, Đếm của vùng chọn.
- **AI**: tạo bảng dữ liệu từ mô tả, viết công thức từ lời ("tổng lương phòng Kế toán"), hỏi đáp về dữ liệu. Công thức nhanh Tổng/Trung bình/Lớn nhất/Nhỏ nhất/Đếm không cần AI.

**Trình chiếu (PowerPoint)**
- Danh sách slide bên trái (nhân bản, di chuyển, xóa). Bố cục: trang bìa, tiêu đề + nội dung, hai cột, chuyển mục, trống.
- Khung chữ, ảnh, hình (chữ nhật, bo góc, elip). Kéo để di chuyển, kéo góc để đổi cỡ, bấm đúp để sửa chữ.
- Cỡ chữ, đậm, nghiêng, màu, căn lề, gạch đầu dòng, màu nền khung, viền, thứ tự lớp. 6 chủ đề màu, nền riêng cho từng slide, ghi chú người trình bày.
- **Trình chiếu toàn màn hình** (F5), mũi tên/phím cách để chuyển, Esc để thoát.
- **AI** soạn cả bài trình chiếu từ một chủ đề; **từ dàn ý** (không cần AI): mỗi dòng là một slide, dòng bắt đầu bằng `-` là ý con. AI viết gọn ý, thêm ý, sửa chính tả, dịch.

Giới hạn (bản cơ bản): Soạn thảo chưa có đầu/chân trang, chú thích, mục lục, trộn ô bảng; ảnh chỉ đặt theo dòng. Bảng tính chưa có biểu đồ, trộn ô, định dạng có điều kiện. Trình chiếu chưa có hiệu ứng chuyển cảnh, bảng/biểu đồ chỉnh sửa được (bảng trong tệp PowerPoint được đọc thành khung chữ). Khi mở tệp Office có những phần này, phần không hỗ trợ sẽ không được giữ lại khi lưu đè; nên "Lưu thành" tệp mới.

## 4. Tự động hóa (workflow)

Thẻ **Tự động hóa** là trình soạn quy trình dạng sơ đồ khối (giống n8n). Mỗi khối nhận danh sách tệp, xử lý, rồi chuyển sang khối kế tiếp.

- **Kích hoạt**: *Chạy bằng tay* (chọn hoặc kéo-thả tệp), *Theo dõi thư mục* (tệp mới được xử lý khi đã ghi xong, kiểm tra mỗi 3 giây), *Hẹn giờ* (hằng ngày lúc HH:MM, chỉ ngày làm việc, hoặc mỗi N phút).
- **27 loại khối**: lấy tệp trong thư mục, điều kiện rẽ nhánh (đuôi tệp, tên, nội dung, số trang, trường đã trích), chuyển .docx, định dạng NĐ30 (kèm yêu cầu bằng lời), Word → PDF, OCR, gộp, tách, đóng dấu chữ, đánh số trang, chèn ảnh con dấu, ký số, nén, mật khẩu, xóa thông tin, trích chữ, **trích thông tin văn bản** (số ký hiệu, ngày, cơ quan, loại, trích yếu, người ký), **AI phân loại**, **AI tóm tắt**, đổi tên theo mẫu, lưu vào thư mục, chuyển tệp gốc, **ghi sổ CSV** (mở bằng Excel), thông báo.
- **Mẫu tên và thư mục dùng biến**: `{ten}`, `{ngay}`, `{nam}`, `{thang}`, `{so_ky_hieu}`, `{ngay_van_ban}`, `{co_quan}`, `{loai}`, `{trich_yeu}`, `{tom_tat}`… Ví dụ `Văn bản đến/{nam}/{loai}`.
- **6 mẫu dùng ngay**: Số hóa văn bản đến, Phát hành văn bản đi, Chuẩn hóa NĐ30 hàng loạt, Phân loại văn bản bằng AI, Gộp hồ sơ cuối ngày, Bản sao có đóng dấu.
- Thao tác: chuột phải trên khung để thêm khối, kéo từ chấm tròn để nối dây, bấm vào khối để sửa thông số ở cột phải. Mỗi lần chạy được ghi lịch sử, kèm tệp kết quả và lỗi. Khối có thể thay đổi tệp gốc hoặc không hoàn tác được (chuyển tệp gốc, ghi đè, ký số, xóa thông tin, mật khẩu) có biểu tượng cảnh báo.
- Không cần AI vẫn chạy được: khối AI tự dùng luật khi chưa có model.

**AI dựng workflow**: gõ mô tả vào ô ✨ phía trên sơ đồ, ví dụ *"Khi có file mới trong thư mục Scan thì OCR, trích số ký hiệu, đổi tên theo số và ngày rồi lưu vào thư mục Văn bản đến và ghi sổ"*. Kết quả được đưa lên sơ đồ để bạn xem lại. Workflow chưa được lưu và chưa bật cho tới khi bạn bấm. Có AI thì model đọc danh mục khối và trả về JSON, sau đó JSON được kiểm tra và tự sửa (thiếu trường, sai kiểu, dây vòng, thiếu kích hoạt…). Không có AI thì bộ luật hiểu các câu thông dụng, kể cả gõ không dấu.

**Trợ lý ra lệnh** (thẻ Trợ lý AI → *Ra lệnh*): gõ việc cần làm, có thể đính kèm hoặc kéo-thả tệp. Ví dụ: *"gộp các file này rồi đánh số trang, đặt mật khẩu 1234 và lưu vào thư mục Hồ sơ"*, *"chạy workflow Số hóa văn bản đến"*, *"tắt Gộp hồ sơ cuối ngày"*, *"mỗi ngày 17h gộp pdf trong thư mục Hồ sơ trong ngày rồi nén"*. Trợ lý lập kế hoạch từng bước, kèm cảnh báo cho bước có rủi ro. Bạn bấm **Thực hiện** thì nó mới làm. Trợ lý chỉ dùng công cụ có sẵn trong ứng dụng. Nó không điều khiển chuột/bàn phím hay chạy lệnh hệ thống.

Workflow chạy nền khi ứng dụng đang mở. Muốn chạy cả khi không mở giao diện (ví dụ trên máy chủ văn thư), dùng `fuai-cli workflow serve`. Đừng chạy cùng lúc với giao diện trên cùng thư mục, vì một tệp có thể bị xử lý hai lần.

Workflow được lưu dạng JSON trong thư mục cấu hình (`%APPDATA%\fuai\workflows` trên Windows, `~/Library/Application Support/fuai/workflows` trên macOS). Có thể xuất/nhập để chia sẻ giữa các máy.

## 5. Dòng lệnh (`fuai-cli`)

```bash
fuai-cli format qd.docx -o qd_ND30.docx --pdf
fuai-cli format qd.docx -p "cỡ chữ 13; lề trái 35mm" --ai --model qwen2.5:3b --ai-roles
fuai-cli analyze qd.docx          # xem nhận diện cấu trúc
fuai-cli check qd.docx            # kiểm tra lỗi thể thức
fuai-cli proofread qd.docx        # AI soát chính tả
fuai-cli spec > mau.json          # xuất thông số, sửa rồi dùng: format --spec mau.json

fuai-cli pdf merge a.pdf b.pdf@1-3 -o gop.pdf
fuai-cli pdf split in.pdf -o thu_muc --every 2        # hoặc --each, --parts 3, --ranges 1-3,4-last
fuai-cli pdf extract in.pdf "1,3-5" -o trich.pdf
fuai-cli pdf delete in.pdf "2,last" -o xoa.pdf
fuai-cli pdf rotate in.pdf --pages odd --angle 90 -o xoay.pdf
fuai-cli pdf reorder in.pdf "last-1" -o dao.pdf
fuai-cli pdf watermark in.pdf "BẢN SAO" -o dau.pdf
fuai-cli pdf number in.pdf --format "Trang {n}/{total}" --bottom -o so.pdf
fuai-cli pdf sign in.pdf chu_ky.png --pages last -o ky.pdf
fuai-cli pdf images a.jpg b.png -o anh.pdf
fuai-cli pdf encrypt in.pdf --user 1234 --no-copy -o mat.pdf
fuai-cli pdf compress | meta | decrypt | text | info …

# Sửa PDF
fuai-cli pdf lines vb.pdf 1                                  # liệt kê dòng chữ trang 1
fuai-cli pdf edit vb.pdf 1 5 "Cần Thơ, ngày 05 tháng 01 năm 2026" -o sua.pdf
fuai-cli pdf replace vb.pdf "Tổ công tác" "Tổ chuyên trách" -o thay.pdf
fuai-cli pdf add-text vb.pdf 1 150 10 "DỰ THẢO" --size 16 -o them.pdf
fuai-cli pdf redact vb.pdf --text "012345678901" --area "1,20,215,80,20" -o xoa.pdf

# Ký số
fuai-cli pdf certs                                            # chứng thư trong máy / USB token
fuai-cli pdf digital-sign vb.pdf --thumbprint <thumbprint> -o ky.pdf
fuai-cli pdf digital-sign vb.pdf --pfx chu_ky.pfx --password *** --image con_dau.png --tsa http://... -o ky.pdf
fuai-cli pdf verify ky.pdf

# OCR
fuai-cli ocr scan.pdf -o scan_timduoc.pdf                    # PDF tìm kiếm được
fuai-cli ocr scan.pdf -o scan.docx                            # sang Word
fuai-cli ocr anh.jpg -o anh.docx --vision --ai --model qwen2.5vl:3b
fuai-cli to-images vb.pdf -o anh --dpi 200

# Tự động hóa
fuai-cli workflow list                                        # workflow đã lưu + mẫu
fuai-cli workflow from-preset 1                               # tạo từ mẫu số 1
fuai-cli workflow build "khi có file mới trong thư mục Scan thì OCR rồi lưu vào thư mục Đến" --save
fuai-cli workflow run "Phát hành văn bản đi" a.docx b.docx    # theo tên, id hoặc tệp .json
fuai-cli workflow serve                                       # chạy nền các workflow đang bật

# AI nhúng
fuai-cli ai --embedded --model qwen2.5-3b-instruct-q4_k_m.gguf pull qwen2.5-3b-instruct-q4_k_m.gguf
fuai-cli format vb.doc -p "chữ ký cách xa hơn" --ai --embedded --model qwen2.5-3b-instruct-q4_k_m.gguf
```

## 6. Cấu trúc mã nguồn

```
crates/fuai-core/       thư viện lõi + fuai-cli
  src/xml.rs              bộ đọc/ghi XML giữ nguyên cấu trúc (round-trip)
  src/docx.rs             gói DOCX: part, relationship, content type
  src/nd30/spec.rs        thông số thể thức NĐ30 (serde JSON)
  src/nd30/classify.rs    nhận diện thành phần bằng luật
  src/nd30/format.rs      áp định dạng, kẻ đường, số trang, bảng chữ ký
  src/nd30/check.rs       kiểm tra lỗi thể thức
  src/nd30/prompt.rs      hiểu yêu cầu bằng lời (luật)
  src/ai/                 kết nối Ollama / OpenAI-compatible, các tác vụ AI
  src/pdf/ops.rs          gộp/tách/xoay/đóng dấu/mật khẩu…
  src/pdf/text.rs         thông dịch luồng nội dung, giải mã phông, vị trí từng ký tự
  src/pdf/edit.rs         sửa chữ, tìm & thay, xóa thật thông tin (redact)
  src/pdf/sign.rs         ký số CMS/PAdES, TSA, kiểm tra chữ ký
  src/pdf/structure.rs    giữ bookmark & biểu mẫu khi gộp
  src/pdf/font.rs         nhúng phông Unicode (cắt gọn subset)
  src/pdf/render.rs       kết xuất trang (PDFium)
  src/ocr.rs              OCR Tesseract / AI thị giác
  src/ai/embedded.rs      AI nhúng llama.cpp
  src/convert.rs          Word ↔ PDF, .doc → .docx
  src/office/doc.rs       soạn thảo: mô hình văn bản, đọc/ghi .docx
  src/office/sheet.rs     bảng tính: ô, kiểu, đọc/ghi .xlsx/.csv
  src/office/formula.rs   bộ tính công thức kiểu Excel
  src/office/slides.rs    trình chiếu: slide, khung, đọc/ghi .pptx
  src/office/ai.rs        AI viết/định dạng/tạo dữ liệu/công thức/slide (+ bộ luật không cần AI)
  src/workflow/mod.rs     mô hình khối, dây nối, lưu/đọc workflow
  src/workflow/exec.rs    bộ chạy (thứ tự tô-pô, xử lý từng khối, lịch sử)
  src/workflow/scheduler.rs  theo dõi thư mục, hẹn giờ, luồng nền
  src/workflow/extract.rs trích số ký hiệu, ngày, trích yếu…
  src/workflow/ai_build.rs   dựng workflow từ câu mô tả (AI + luật)
  src/workflow/assistant.rs  trợ lý ra lệnh: lập kế hoạch, cảnh báo rủi ro
  src/workflow/presets.rs mẫu có sẵn
crates/fuai-gui/        giao diện egui/eframe (flow_tab.rs: trình soạn sơ đồ)
vendor/egui-snarl/        thư viện sơ đồ khối egui-snarl 0.7.1 (MIT/Apache), có sửa lỗi căn khung nhìn
```

## 7. Tự cập nhật

Ứng dụng tự kiểm tra bản mới khi mở (tối đa mỗi 6 giờ). Khi có bản mới, ứng dụng tải ngầm rồi hiện thông báo **"Khởi động lại & cập nhật"**. Bấm vào thì ứng dụng tự cài và mở lại. Bạn có thể tắt hoặc bật trong **Cài đặt → Cập nhật phần mềm**, chọn "Bỏ qua bản này", hoặc bật "Tự cài khi đóng ứng dụng".

An toàn:
- Mỗi bản phát hành có tệp `latest.json` được **ký bằng Ed25519**. Khóa công khai được gắn vào ứng dụng lúc build, nên tệp bị sửa hoặc giả mạo sẽ bị từ chối.
- Gói tải về được kiểm tra **SHA-256** trước khi cài.
- Nếu ứng dụng cài trong `Program Files` (Windows) hoặc `/Applications` cần quyền quản trị, hệ điều hành sẽ hỏi xác nhận.

**Thiết lập một lần cho kho GitHub của bạn:**
1. `pip install cryptography && python3 scripts/gen-update-key.py`
2. Vào GitHub → *Settings → Secrets and variables → Actions*:
   - Secret `UPDATE_PRIVATE_KEY` = khóa riêng (giữ bí mật, không chia sẻ)
   - Variable `UPDATE_PUBLIC_KEY` = khóa công khai

**Phát hành bản mới:** ghi nội dung thay đổi vào `RELEASE_NOTES.md`, rồi:
```bash
git tag v0.4.0 && git push origin v0.4.0
```
CI tự đặt số phiên bản theo tag, build Windows và macOS, tạo `latest.json` có chữ ký và đăng lên GitHub Releases. Các máy đang dùng sẽ tự nhận bản mới.

**Máy chủ nội bộ (không dùng GitHub):** đặt `latest.json`, `latest.json.sig` và các gói lên máy chủ web của đơn vị. Tạo các tệp này bằng `scripts/make-update-manifest.py`. Sau đó nhập địa chỉ vào *Cài đặt → Máy chủ cập nhật nội bộ*, hoặc gắn sẵn lúc build bằng biến `FUAI_UPDATE_URL`.

Dòng lệnh: `fuai-cli update` (kiểm tra), `fuai-cli update --install` (tải và cài).

## 8. Lưu ý

- **Sửa chữ trong PDF**: dòng được sửa sẽ viết lại bằng chính phông gốc nếu phông đó có đủ ký tự; nếu không (phông nhúng dạng subset thiếu chữ), dùng phông hệ thống tương tự (Times New Roman/Arial, đậm/nghiêng) nên nét chữ có thể hơi khác. Chữ nằm trong Form XObject chưa sửa được bằng "Sửa chữ" (vẫn xóa được bằng redact).
- **Ký số bằng USB token (Windows) / Keychain (macOS)** gọi qua API của hệ điều hành (.NET SignedCms / `security cms`); token sẽ hỏi mã PIN như khi ký bằng phần mềm của nhà cung cấp. Chứng thư cần được tin cậy (CA Việt Nam đã cài gốc) thì Adobe Reader mới báo "hợp lệ" màu xanh.
- **OCR bằng AI thị giác** cần Ollama (AI nhúng chưa đọc ảnh) và chỉ xuất được văn bản/Word (không có tọa độ để làm PDF tìm kiếm được — việc đó dùng Tesseract).
- **Tự động hóa**: workflow chỉ chạy khi ứng dụng đang mở (hoặc khi chạy `fuai-cli workflow serve`); máy tắt hoặc ngủ thì lượt hẹn giờ bị lỡ sẽ chạy bù khi mở lại trong vòng 6 giờ. Theo dõi thư mục dùng cơ chế quét định kỳ (mỗi 3 giây), chạy được cả với thư mục mạng dùng chung.
- Mốc độ dài đường kẻ trong Word được ước lượng theo độ rộng chữ Times New Roman.
