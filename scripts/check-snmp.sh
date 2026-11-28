#!/usr/bin/env bash
# Local-only interoperability test. These public dummy passphrases are never production credentials.
set -euo pipefail
netpulse_agent_binary="${NETPULSE_SNMPD:-snmpd}"
netpulse_agent_dir="$(mktemp -d /tmp/netpulse-snmp-check.XXXXXX)"
netpulse_agent_pid=""
cleanup() {
  if [[ -n "$netpulse_agent_pid" ]]; then
    kill "$netpulse_agent_pid" 2>/dev/null || true
    wait "$netpulse_agent_pid" 2>/dev/null || true
  fi
  rm -rf "$netpulse_agent_dir"
}
trap cleanup EXIT
netpulse_agent_port="$(node --input-type=module -e 'import dgram from "node:dgram";const s=dgram.createSocket("udp4");s.bind(0,"127.0.0.1",()=>{console.log(s.address().port);s.close();});')"
mkdir -p "$netpulse_agent_dir/persistent"
cat > "$netpulse_agent_dir/snmpd.conf" <<CONFIG
agentaddress udp:127.0.0.1:$netpulse_agent_port
createUser netpulse-test SHA-256 "NetPulseTestAuth" AES "NetPulseTestPriv"
rouser netpulse-test priv
sysLocation NetPulse localhost interoperability test
CONFIG
SNMP_PERSISTENT_DIR="$netpulse_agent_dir/persistent" MIBS= "$netpulse_agent_binary" -f -Lo -C -c "$netpulse_agent_dir/snmpd.conf" -p "$netpulse_agent_dir/agent.pid" > "$netpulse_agent_dir/agent.log" 2>&1 &
netpulse_agent_pid=$!
# Wait for this isolated agent to own its loopback UDP socket.
node --input-type=module -e '
import dgram from "node:dgram";
const port=Number(process.argv[1]);const deadline=Date.now()+5000;
function probe(){const socket=dgram.createSocket("udp4");socket.once("error",error=>{socket.close();if(error.code==="EADDRINUSE")process.exit(0);else process.exit(1);});socket.bind(port,"127.0.0.1",()=>socket.close(()=>{if(Date.now()>deadline)process.exit(1);else setTimeout(probe,50);}));}probe();' "$netpulse_agent_port" || { cat "$netpulse_agent_dir/agent.log"; exit 1; }
NETPULSE_SNMP_TEST_PORT="$netpulse_agent_port" node scripts/telemetry-smoke.mjs
