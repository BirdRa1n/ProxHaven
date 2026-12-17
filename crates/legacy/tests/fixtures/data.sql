-- Mesmas quantidades da instalação atual, com nomes e endereços fictícios e nenhum problema.
INSERT INTO vps (id, name, host, wg_private_key, wg_interface, gw_ip, gw_iface) VALUES
  (1, 'vps-a', '203.0.113.10', 'SENTINELA-WG', 'wg0', '10.10.0.2', 'wg0'),
  (2, 'vps-b', '203.0.113.20', 'SENTINELA-WG', 'wg0', '10.20.0.2', 'wg1');
INSERT INTO lxc (id, vmid, name, wg_private_key, wg_address) VALUES
  (1, 201, 'web', 'SENTINELA-LXC', '10.10.0.3/24'), (2, 202, 'db', NULL, NULL), (3, 203, 'fila', NULL, NULL),
  (4, 204, 'arquivos', NULL, NULL), (5, 205, 'jogos', NULL, NULL), (6, 206, 'monitor', NULL, NULL);
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 17)
INSERT INTO port_rules (id, vps_id, lxc_id, port, protocol, mode, target_ip, target_port, enabled, source)
  SELECT i, 1, 1, 20000 + i, 'tcp', 'host', '192.0.2.21', 20000 + i, i <= 11, 'panel' FROM n;
INSERT INTO api_credentials (id, name, provider, api_token) VALUES (1, 'conta', 'cloudflare', 'SENTINELA-API');
INSERT INTO cf_tunnels (id, lxc_id, name, token, account_id, api_token, cred_id) VALUES
  (1, 1, 'tunel-1', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1),
  (2, 2, 'tunel-2', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1),
  (3, 3, 'tunel-3', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1),
  (4, 4, 'tunel-4', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1),
  (5, 5, 'tunel-5', 'SENTINELA-TUNEL', 'SENTINELA-CONTA', 'SENTINELA-API', 1);
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 8)
INSERT INTO cf_routes (id, tunnel_id, public_url, service)
  SELECT i, 1 + (i - 1) % 5, 'app' || i || '.example.com', 'http://localhost:80' FROM n;
