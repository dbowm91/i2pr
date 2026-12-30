import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import net.i2p.crypto.EncType;
import net.i2p.crypto.KeyGenerator;
import net.i2p.crypto.KeyPair;
import net.i2p.crypto.SigType;
import net.i2p.data.Destination;
import net.i2p.data.Hash;
import net.i2p.data.KeyCertificate;
import net.i2p.data.Lease2;
import net.i2p.data.LeaseSet2;
import net.i2p.data.PublicKey;
import net.i2p.data.SigningPrivateKey;
import net.i2p.data.SigningPublicKey;
import net.i2p.data.SimpleDataStructure;
import net.i2p.data.TunnelId;

/** Stock serializer/signature oracle only: no router, session, or sockets. */
public final class Plan637StockLeaseSet2 {
    public static void main(String[] args) throws Exception {
        if (args.length != 1) throw new IllegalArgumentException("private output directory required");
        Path out = Path.of(args[0]);
        if (!Files.isDirectory(out)) throw new IllegalArgumentException("directory missing");
        KeyGenerator generator = KeyGenerator.getInstance();
        KeyPair identityKey = generator.generatePKIKeys(EncType.ECIES_X25519);
        SimpleDataStructure[] signing = generator.generateSigningKeys(SigType.EdDSA_SHA512_Ed25519);
        SigningPublicKey signingPublic = (SigningPublicKey) signing[0];
        SigningPrivateKey signingPrivate = (SigningPrivateKey) signing[1];
        Destination destination = new Destination();
        destination.setPublicKey(identityKey.getPublic());
        destination.setSigningPublicKey(signingPublic);
        destination.setCertificate(new KeyCertificate(signingPublic, identityKey.getPublic()));
        destination.setPadding(new byte[320]);
        KeyPair sessionKey = generator.generatePKIKeys(EncType.ECIES_X25519);
        byte[] staticKey = sessionKey.getPublic().getData();
        long now = (System.currentTimeMillis() / 1000) * 1000;
        write(out, "hybrid-only", destination, signingPrivate, staticKey, now,
              new EncType[]{ EncType.MLKEM768_X25519 });
        write(out, "dual", destination, signingPrivate, staticKey, now,
              new EncType[]{ EncType.MLKEM768_X25519, EncType.ECIES_X25519 });
        write(out, "classical", destination, signingPrivate, staticKey, now,
              new EncType[]{ EncType.ECIES_X25519 });
    }

    private static void write(Path out, String shape, Destination destination,
                              SigningPrivateKey signing, byte[] staticKey, long now,
                              EncType[] types) throws Exception {
        LeaseSet2 record = new LeaseSet2();
        record.setDestination(destination);
        record.setPublished(now);
        for (EncType type : types) {
            record.addEncryptionKey(new PublicKey(type, staticKey.clone()));
        }
        Lease2 lease = new Lease2();
        byte[] gateway = new byte[32];
        Arrays.fill(gateway, (byte) 0x42);
        lease.setGateway(new Hash(gateway));
        lease.setTunnelId(new TunnelId(12345));
        lease.setEndDate(now + 300000);
        record.addLease(lease);
        record.sign(signing);
        if (!record.verifySignature()) throw new IllegalStateException("stock signature failed");
        try (OutputStream stream = Files.newOutputStream(out.resolve(shape + ".ls2"))) {
            record.writeBytes(stream);
        }
        System.out.println("stock-signed-ls2=" + shape + " keys=" + types.length);
    }
}
