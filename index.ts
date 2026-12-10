import obj from './vvv.json';

const wallets: any = [];


for (let index = 0; index < obj.addrs.length; index++) {
    const addrs = obj.addrs[index];
    const x = obj.xs[index];

    wallets.push({ address: addrs, x, pkscript: '', value: 50, spent: false })
}

await Bun.write('target.json', JSON.stringify({
    start_hex: '',
    wallets
}))