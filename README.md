# go-21953-btc — demo cơ chế dò private key (trên ví tự sinh)

Project này KHÔNG nhắm vào bất kỳ địa chỉ Bitcoin thật nào (không phải 21.953 ví
Patoshi, không phải `1FvzCL...`). Nó tự sinh một cặp key Bitcoin mới, rồi dò lại
đúng cặp key đó, để minh hoạ cơ chế mà trang "Patoshi Paper" dùng:

1. **Sinh key** (`cmd/gen`): tạo private key ngẫu nhiên, tính public key = k·G,
   suy ra địa chỉ. Ghi `target.json` (chỉ có địa chỉ + toạ độ X + một điểm xuất
   phát gợi ý cho scanner) và `secret/private_key.txt` (đáp án, để mày đối chiếu).

2. **Dò** (`cmd/scan`): đọc `target.json`, chia vùng dò cho **100 goroutine**
   chạy song song (giống nhiều Web Worker của trang gốc). Goroutine thứ `w` quét
   các key `start+w, start+w+100, start+w+200, ...` (bước nhảy = số goroutine,
   để không ai trùng key ai). Mỗi goroutine tự cộng điểm tuần tự (`P = P + stride·G`),
   gom theo lô 1024 điểm rồi dùng **Montgomery's batch inversion** để đổi sang toạ
   độ X affine chỉ với 1 phép chia modulo cho cả lô — đúng tối ưu trang web kia mô
   tả. So X với mục tiêu, khớp thì báo qua channel, các goroutine còn lại dừng theo
   cờ atomic, rồi verify lại bằng cách tính ra địa chỉ.

Vì `cmd/gen` cho scanner một **vùng dò nhỏ** (20 triệu bước, không phải 2^256),
nó chắc chắn tìm ra sau vài giây. Với một ví thật bất kỳ trên blockchain, không
ai cho biết "vùng dò" như vậy, nên việc dò là vô vọng — đúng như trang Patoshi
tự thừa nhận trong phần "probability".

## Chạy

```powershell
cd D:\Code\go-21953-btc
go run ./cmd/gen     # tạo ví demo + target.json
go run ./cmd/scan    # dò lại, sẽ tìm ra trong vài giây
```

Dùng `golang.org/x/crypto/ripemd160` cho bước hash160 (xem `go.mod`/`go.sum`).
Lần build đầu cần mạng để Go tải module này (`go mod download` hoặc tự động khi
`go run`/`go build`); sau đó nằm trong module cache, không cần mạng nữa.

> **Đã sửa 1 lỗi**: hằng số `Gy` (toạ độ Y của điểm gốc G) ở bản đầu bị thiếu 1
> ký tự hex, khiến G không thực sự nằm trên đường cong secp256k1 thật (dù demo
> vẫn chạy nhất quán vì gen/scan dùng chung "đường cong sai" đó). Đã verify lại
> bằng tay và sửa đúng giá trị chuẩn.

## Cấu trúc

```
cmd/gen/main.go      sinh key demo + target.json
cmd/scan/main.go     scanner (thuật toán chính)
pkg/curve/curve.go   secp256k1: cộng/nhân điểm, batch inversion
pkg/btcaddr/addr.go  public key -> địa chỉ (hash160 + Base58Check)
secret/              private_key.txt — đáp án, sinh ra sau khi chạy gen
```
