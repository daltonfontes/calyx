# Validação com modelos de verdade

Quase tudo na Calyx foi testado com modelos falsos (`--fake-models`): eles
conferem a estrutura dos programas, não a qualidade das respostas. Esta
página é o roteiro para medir com um modelo de verdade, e o lugar dos
números quando eles existirem.

## O que medir

| Eval | Pergunta | Casos |
|---|---|---|
| [`examples/evals/atendimento.clyx`](../../examples/evals/atendimento.clyx) | A triagem do atendimento manda cada mensagem para o caminho certo (dúvida, reembolso, reclamação)? Com o modelo e o prompt do atendimento, importados dele | 19, cada um 3 vezes (a variação do modelo) |
| [`examples/evals/roteador.clyx`](../../examples/evals/roteador.clyx) | O roteador (barato primeiro, caro só sem confiança) acerta a categoria? Quanto custa, contra usar só um dos modelos? Quantos chamados vão para uma pessoa (nenhuma resposta com confiança)? | 17 |
| [`examples/evals/triagem.clyx`](../../examples/evals/triagem.clyx) | A classificação de chamados acerta, e o resumo é bom (eval `resumos`, nota dada por um juiz)? | 4 |

Os casos incluem mensagens ambíguas de propósito (bravo mas pedindo
reembolso; reclamação com uma pergunta no fim): é nelas que um modelo
barato erra.

## Como rodar (na sua máquina, com a sua chave)

Com a Calyx 0.36 ou mais nova, de um clone do repositório:

```powershell
$env:GEMINI_API_KEY = "sua-chave"     # ou cole na aba Providers do Studio
calyx eval examples/evals/atendimento.clyx --models rapido,bom --json > atendimento.json
calyx eval examples/evals/roteador.clyx --json > roteador.json
calyx eval examples/evals/roteador.clyx --models lite,flash --json > roteador-modelos.json
calyx eval examples/evals/triagem.clyx --json > triagem.json
```

Ou pelo Studio: `calyx studio examples/evals`, aba **Providers** para a
chave, aba **Evals** para rodar (desmarque **Fake models**).

O plano gratuito do Gemini tem limite de chamadas por minuto: com ele, use
`--jobs 1` ou `--jobs 2`. São cerca de 150 chamadas no total.

Os arquivos `.json` têm as respostas, as notas, o custo e o tempo de cada
caso; não têm a chave. Cada caso também fica no diário
(`.calyx/runs/`): um caso que falhou pode ser aberto no Studio, na aba
**Runs**, para ver o que o modelo respondeu.

## O que se aprende com os resultados

- **Onde o prompt erra:** casos que falham nos dois modelos são o prompt
  (ou o caso) que precisa mudar, não o modelo.
- **Se o modelo barato basta:** a diferença de nota entre `rapido` e `bom`,
  contra a diferença de custo.
- **Se o roteador compensa:** nota e custo do roteador contra cada modelo
  sozinho, e quantos chamados ele manda para uma pessoa.
- Mudou o critério de nota? `calyx eval ... --regrade` dá a nota de novo às
  mesmas respostas, sem pagar as chamadas outra vez.

## O que os evals já mostraram, sem modelo

Escrever os casos já achou um problema de desenho: o tipo `Intent` do
atendimento (`Duvida | Reembolso | Reclamacao`) não tem lugar para um
elogio ou uma mensagem que não é nenhum dos três. Qualquer resposta da
triagem estaria errada, e o elogio iria para `acalmar`, o caminho das
reclamações. O roteador tem `Other` para isso; o atendimento não.

## Resultados

*Ainda não medidos.* Quando os `.json` existirem, os números entram aqui:
nota por eval e por modelo, custo por caso e os casos que falham.
