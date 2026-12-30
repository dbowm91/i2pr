// Independent stock i2pd LeaseSet2 parser oracle. Never starts a router.
#include <array>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <stdexcept>
#include <string>
#include <utility>

#include "Crypto.h"
#include "LeaseSet.h"

#if !OPENSSL_PQ
#error "The exact stock parser must be built with post-quantum OpenSSL support"
#endif

int main(int argc, char** argv)
{
    if (argc != 2)
        return 64;
    i2p::crypto::InitCrypto(false);
    int result = 0;
    try {
        constexpr std::array<std::pair<const char*, std::uint16_t>, 3> cases{{
            {"hybrid-only", 6}, {"dual", 6}, {"classical", 4},
        }};
        for (const auto& [shape, expected] : cases) {
            std::array<std::uint8_t, 4097> bytes{};
            std::ifstream input(std::filesystem::path(argv[1]) /
                                (std::string(shape) + ".ls2"), std::ios::binary);
            if (!input)
                throw std::runtime_error("missing fixture");
            input.read(reinterpret_cast<char*>(bytes.data()), bytes.size());
            const auto size = static_cast<std::size_t>(input.gcount());
            if (!input.eof() || size == 0 || size > 4096)
                throw std::runtime_error("fixture bounds");
            {
                i2p::data::LeaseSet2 record(i2p::data::NETDB_STORE_TYPE_STANDARD_LEASESET2,
                    bytes.data(), size, true, nullptr,
                    i2p::data::CRYPTO_KEY_TYPE_ECIES_MLKEM768_X25519_AEAD);
                if (!record.IsValid() || record.IsIncompatibleCrypto() ||
                    record.GetBufferLen() != size || record.GetEncryptionType() != expected)
                    throw std::runtime_error("stock signature or key selection mismatch");
            }
            bytes[size - 1] ^= 1;
            {
                i2p::data::LeaseSet2 tampered(i2p::data::NETDB_STORE_TYPE_STANDARD_LEASESET2,
                    bytes.data(), size, true, nullptr,
                    i2p::data::CRYPTO_KEY_TYPE_ECIES_MLKEM768_X25519_AEAD);
                if (tampered.IsValid())
                    throw std::runtime_error("stock signature tamper accepted");
            }
            std::cout << "stock-i2pd-ls2-selected=" << shape << " type=" << expected << '\n';
        }
    } catch (const std::exception& error) {
        std::cerr << "stock i2pd LS2 fixture refused: " << error.what() << '\n';
        result = 1;
    }
    i2p::crypto::TerminateCrypto();
    return result;
}
