#include <charconv>
#include <cstdint>
#include <fstream>
#include <iostream>
#include <iterator>
#include <string>
#include <vector>

// Reference process protocol: worker <read-only-input> <private-output> <xor-key-0..255>.
// The supervisor, not this process, owns sealing, validation, WAL, and manifests.
int main(int argc, char** argv) {
    if (argc != 4) { std::cerr << "usage: worker INPUT OUTPUT KEY\n"; return 2; }
    unsigned key = 0;
    const std::string key_text(argv[3]);
    const auto parsed = std::from_chars(key_text.data(), key_text.data() + key_text.size(), key);
    if (parsed.ec != std::errc{} || parsed.ptr != key_text.data() + key_text.size() || key > 255) return 3;
    std::ifstream input(argv[1], std::ios::binary);
    if (!input) return 4;
    std::vector<std::uint8_t> bytes{std::istreambuf_iterator<char>(input), {}};
    for (auto& byte : bytes) byte ^= static_cast<std::uint8_t>(key);
    std::ofstream output(argv[2], std::ios::binary | std::ios::trunc);
    if (!output) return 5;
    output.write(reinterpret_cast<const char*>(bytes.data()), static_cast<std::streamsize>(bytes.size()));
    output.flush();
    return output ? 0 : 6;
}

