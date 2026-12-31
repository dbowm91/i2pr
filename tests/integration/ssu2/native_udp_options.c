/* Native-only, disposable loopback fixture; not linked into the router. */
#ifdef _WIN32
#define _WIN32_WINNT 0x0600
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
typedef SOCKET sock_t;
typedef int addr_len_t;
typedef int io_len_t;
#define INVALID_FD INVALID_SOCKET
#define close_fd closesocket
#define error_code WSAGetLastError
#define TOO_LARGE WSAEMSGSIZE
#else
#ifdef __APPLE__
#define __APPLE_USE_RFC_3542
#endif
#include <errno.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>
typedef int sock_t;
typedef socklen_t addr_len_t;
typedef ssize_t io_len_t;
#define INVALID_FD (-1)
#define close_fd close
static int error_code(void) { return errno; }
#define TOO_LARGE EMSGSIZE
#endif
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void require(int condition, const char *stage) {
    if (!condition) {
        fprintf(stderr, "FAIL %s (native error %d)\n", stage, error_code());
        exit(EXIT_FAILURE);
    }
}

static void set_int(sock_t fd, int level, int option, int value) {
    require(setsockopt(fd, level, option, (const char *)&value, sizeof(value)) == 0,
            "set socket option");
}

static int get_int(sock_t fd, int level, int option) {
    int value = -1;
    addr_len_t length = (addr_len_t)sizeof(value);
    require(getsockopt(fd, level, option, (char *)&value, &length) == 0,
            "read socket option");
    require(length == (addr_len_t)sizeof(value), "socket option width");
    return value;
}

static sock_t loopback_socket(int family, struct sockaddr_storage *address,
                              addr_len_t *length) {
    sock_t fd = socket(family, SOCK_DGRAM, IPPROTO_UDP);
    require(fd != INVALID_FD, "create UDP socket");
    memset(address, 0, sizeof(*address));
    if (family == AF_INET) {
        struct sockaddr_in *v4 = (struct sockaddr_in *)address;
        v4->sin_family = AF_INET;
        v4->sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        *length = (addr_len_t)sizeof(*v4);
#ifdef __APPLE__
        v4->sin_len = (uint8_t)sizeof(*v4);
#endif
    } else {
        struct sockaddr_in6 *v6 = (struct sockaddr_in6 *)address;
        set_int(fd, IPPROTO_IPV6, IPV6_V6ONLY, 1);
        v6->sin6_family = AF_INET6;
        v6->sin6_addr = in6addr_loopback;
        *length = (addr_len_t)sizeof(*v6);
#ifdef __APPLE__
        v6->sin6_len = (uint8_t)sizeof(*v6);
#endif
    }
    require(bind(fd, (const struct sockaddr *)address, *length) == 0, "bind loopback");
    require(getsockname(fd, (struct sockaddr *)address, length) == 0, "read local address");
    require(address->ss_family == family, "bound address family");
    if (family == AF_INET) {
        const struct sockaddr_in *v4 = (const struct sockaddr_in *)address;
        require(v4->sin_addr.s_addr == htonl(INADDR_LOOPBACK) && v4->sin_port != 0,
                "exact allocated IPv4 loopback");
    } else {
        const struct sockaddr_in6 *v6 = (const struct sockaddr_in6 *)address;
        require(IN6_IS_ADDR_LOOPBACK(&v6->sin6_addr) && v6->sin6_port != 0,
                "exact allocated IPv6 loopback");
    }
#ifdef _WIN32
    DWORD timeout = 2000;
#else
    struct timeval timeout = {2, 0};
#endif
    require(setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, (const char *)&timeout,
                       sizeof(timeout)) == 0, "bounded receive timeout");
    return fd;
}

static void df_roundtrip(sock_t fd, int family) {
    int level = family == AF_INET ? IPPROTO_IP : IPPROTO_IPV6;
#if defined(__linux__)
    int option = family == AF_INET ? IP_MTU_DISCOVER : IPV6_MTU_DISCOVER;
    int off = family == AF_INET ? IP_PMTUDISC_DONT : IPV6_PMTUDISC_DONT;
    int on = family == AF_INET ? IP_PMTUDISC_DO : IPV6_PMTUDISC_DO;
#elif defined(__APPLE__)
    int option = family == AF_INET ? IP_DONTFRAG : IPV6_DONTFRAG;
    int off = 0;
    int on = 1;
#elif defined(_WIN32)
    int option = family == AF_INET ? IP_MTU_DISCOVER : IPV6_MTU_DISCOVER;
    int off = IP_PMTUDISC_DONT;
    int on = IP_PMTUDISC_DO;
#else
#error Unsupported native fixture platform
#endif
    set_int(fd, level, option, off);
    require(get_int(fd, level, option) == off, "read back disabled DF control");
    set_int(fd, level, option, on);
    require(get_int(fd, level, option) == on, "read back enabled DF");
}

static void exchange(sock_t sender, sock_t receiver,
                     const struct sockaddr_storage *address, addr_len_t length,
                     const char *marker) {
    char received[32] = {0};
    int size = (int)strlen(marker);
    require(sendto(sender, marker, size, 0, (const struct sockaddr *)address, length)
                == size, "small datagram accepted");
    require(recv(receiver, received, (int)sizeof(received), 0) == size,
            "small datagram received within bound");
    require(memcmp(received, marker, (size_t)size) == 0, "exact marker");
}

static void connected_mtu(sock_t fd, int family) {
    const char *label = family == AF_INET ? "IPv4" : "IPv6";
#if defined(__linux__) || defined(_WIN32)
    int level = family == AF_INET ? IPPROTO_IP : IPPROTO_IPV6;
    int option = family == AF_INET ? IP_MTU : IPV6_MTU;
    int mtu = get_int(fd, level, option);
    require(mtu >= 1280, "connected loopback IP MTU");
    printf("%s connected-loopback-mtu=%d\n", label, mtu);
#elif defined(__APPLE__)
    if (family == AF_INET) {
        puts("IPv4 connected-loopback-mtu=not-covered");
    } else {
        struct ip6_mtuinfo info = {0};
        addr_len_t length = (addr_len_t)sizeof(info);
        require(getsockopt(fd, IPPROTO_IPV6, IPV6_PATHMTU, (char *)&info, &length) == 0,
                "read IPv6 connected path MTU");
        require(length == (addr_len_t)sizeof(info) && info.ip6m_mtu >= 1280, "IPv6 connected MTU");
        printf("%s connected-loopback-mtu=%lu\n", label, (unsigned long)info.ip6m_mtu);
    }
#endif
}

static void probe(int family) {
    struct sockaddr_storage source, target;
    addr_len_t source_len, target_len;
    sock_t receiver = loopback_socket(family, &target, &target_len);
    sock_t sender = loopback_socket(family, &source, &source_len);
    static const char oversized[65536] = {0};
    const char *label = family == AF_INET ? "IPv4" : "IPv6";

    df_roundtrip(sender, family);
    exchange(sender, receiver, &target, target_len, "before");
    io_len_t written = sendto(sender, oversized, (int)sizeof(oversized), 0,
                              (const struct sockaddr *)&target, target_len);
    int failure = error_code();
    require(written < 0 && failure == TOO_LARGE, "oversized UDP rejected by kernel");
    exchange(sender, receiver, &target, target_len, "after");
    printf("%s df-readback=off/on oversized-error=%d post-error-receive=ok\n", label, failure);

    require(connect(sender, (const struct sockaddr *)&target, target_len) == 0,
            "connect disposable loopback sender");
    connected_mtu(sender, family);
    require(close_fd(sender) == 0, "close sender");
    require(close_fd(receiver) == 0, "close receiver");
}

int main(void) {
#ifdef _WIN32
    WSADATA wsa;
    require(WSAStartup(MAKEWORD(2, 2), &wsa) == 0, "initialize Winsock");
#endif
    probe(AF_INET);
    probe(AF_INET6);
#ifdef _WIN32
    require(WSACleanup() == 0, "cleanup Winsock");
#endif
    puts("native loopback UDP option fixture: PASS");
    return EXIT_SUCCESS;
}
