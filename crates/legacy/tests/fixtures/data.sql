-- Mesmas quantidades da instalação atual, com nomes e endereços fictícios e nenhum problema.
-- A vps-b deixa em branco o que o WG Manager preenche com valores padrão.
INSERT INTO vps (id, name, host, ssh_port, ssh_user, ssh_key_path, ssh_host_key, wg_public_key, wg_private_key,
                 wg_address, wg_listen_port, wg_interface, pub_interface, gw_ip, gw_iface, lan_iface) VALUES
  (1, 'vps-a', '203.0.113.10', 2222, 'admin', '/opt/wg-proxy-manager/keys/vps_1.key', 'ssh-ed25519 AAAAFICTICIA',
   'PUBLICA-A', 'SENTINELA-WG', '10.10.0.1/24', 51821, 'wg5', 'eth0', '10.10.0.2', 'wg0', 'vmbr1'),
  (2, 'vps-b', '203.0.113.20', NULL, NULL, NULL, NULL, NULL, 'SENTINELA-WG', NULL, NULL, 'wg0', NULL, '10.20.0.2',
   'wg1', NULL);
INSERT INTO lxc (id, vmid, name, wg_public_key, wg_private_key, wg_address, wg_vps_id) VALUES
  (1, 201, 'web', 'PUBLICA-LXC', 'SENTINELA-LXC', '10.10.0.3/24', 1), (2, 202, 'db', NULL, NULL, NULL, NULL),
  (3, 203, 'fila', NULL, NULL, NULL, NULL), (4, 204, 'arquivos', NULL, NULL, NULL, NULL),
  (5, 205, 'jogos', NULL, NULL, NULL, NULL), (6, 206, 'monitor', NULL, NULL, NULL, NULL);
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 17)
INSERT INTO port_rules (id, vps_id, lxc_id, port, protocol, mode, target_ip, target_port, enabled, source)
  SELECT i, 1, 1, 20000 + i, 'tcp', 'host', '192.0.2.21', 20000 + i, i <= 11, 'panel' FROM n;
INSERT INTO api_credentials (id, name, provider, account_id, api_token) VALUES
  (1, 'conta', 'cloudflare', 'SENTINELA-CONTA', 'SENTINELA-API');
INSERT INTO cf_tunnels (id, lxc_id, name, tunnel_id, token, account_id, api_token, cred_id) VALUES
  (1, 1, 'tunel-1', 'cf-1', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1),
  (2, 2, 'tunel-2', 'cf-2', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1),
  (3, 3, 'tunel-3', 'cf-3', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1),
  (4, 4, 'tunel-4', 'cf-4', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1),
  (5, 5, 'tunel-5', 'cf-5', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1);
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 8)
INSERT INTO cf_routes (id, tunnel_id, public_url, service)
  SELECT i, 1 + (i - 1) % 5, 'app' || i || '.example.com', 'http://localhost:80' FROM n;
