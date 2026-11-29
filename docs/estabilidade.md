# Estabilidade: o que a Calyx promete entre versões

A Calyx ainda está abaixo da 1.0. Esta página diz o que já não muda sem
aviso, o que pode mudar, e como cada promessa é conferida. Ela é a base da
1.0: na 1.0, o que está marcado como **estável** aqui passa a seguir
[versionamento semântico](https://semver.org) estrito.

## Resumo

| O quê | Hoje (0.x) | Conferido por |
|---|---|---|
| **Execuções em andamento** (o diário) | Estável: toda versão lê os diários das anteriores (desde a 0.3.7) | `journals_of_earlier_versions_replay` reproduz diários guardados de versões anteriores |
| **O programa compilado** dos exemplos | Estável: uma versão nova compila cada exemplo para o mesmo programa, então retoma as execuções da anterior | `the_examples_compile_to_the_programs_older_versions_did` fixa o hash de cada exemplo |
| **Códigos de diagnóstico** (`E0602`, `W0601`...) | Estável: um código mantém o sentido e nunca é reaproveitado | `the_registry_of_codes_is_up_to_date` e [`codigos.md`](codigos.md) |
| **JSON dos diagnósticos** (`calyx check --format json`) | Estável: campos só são acrescentados | testes da CLI |
| **Códigos de saída da CLI** | Estável (tabela abaixo) | testes da CLI |
| **Contrato com as tools (MCP)** | Estável: chaves de `_meta` e prefixos de erro só são acrescentados | testes de escrita (`writes.rs`) contra `examples/tools/fake_store.py` |
| **A linguagem** (sintaxe e semântica) | Pode mudar numa versão menor (0.x.0), sempre com aviso no CHANGELOG | — |
| **A CLI** (comandos e opções) | Pode mudar numa versão menor, com aviso | — |
| **Representação intermediária** (`--ir-json`), API do Studio, formato de `.calyx/evals/` | Internos: podem mudar em qualquer versão | — |

## Execuções em andamento

É a promessa mais importante: uma execução pode esperar dias por uma
aprovação, e uma atualização da Calyx no meio dela não pode perdê-la.

- **Regra (D23):** uma execução termina na versão que a começou, ou numa
  mais nova que compila o programa dela para o mesmo programa. Com o
  binário da versão antiga guardado (`~/.calyx/versions/`), ela sempre
  termina. Os passos estão em [operacao.md, seção 4](operacao.md#4-atualizar-a-versão-da-calyx).
- **O formato do diário** tem versão (`"version": 1` no cabeçalho). Uma
  versão da Calyx que mudar o formato continua lendo o anterior. A cada
  release, um diário gravado por ela pode ser guardado em
  `compiler/calyx-cli/tests/journals/<versão>/`, e todas as versões
  seguintes precisam reproduzi-lo (`calyx replay`) até a mesma resposta.
- **O hash do programa** ignora os campos vazios da representação
  intermediária. Por isso, acrescentar um recurso à linguagem não impede a
  retomada das execuções de programas que não o usam. O teste fixa o hash
  de cada exemplo e programa de teste. Uma mudança que altere algum hash
  precisa ser de propósito, e a release diz isso.
- Um `eval` não entra no hash: criar ou mudar um eval não afeta execuções.

## Códigos de diagnóstico

- Cada código tem um sentido, registrado em [`codigos.md`](codigos.md), com
  as mensagens que traz. O arquivo é gerado do código-fonte, e o teste
  falha quando um código aparece, some ou muda de mensagem sem que o
  registro seja atualizado: a mudança aparece na revisão.
- **Um código nunca é reaproveitado.** Quando uma verificação deixa de
  existir, o código dela não volta com outro sentido.
- O texto de uma mensagem pode melhorar (mais claro, mais preciso). O
  código, a gravidade (`E` é erro, `W` é aviso) e o que ele aponta não
  mudam.
- Um aviso pode virar erro só numa versão menor, com aviso no CHANGELOG.

## JSON dos diagnósticos

`calyx check --format json` dá uma lista de objetos com `severity`,
`code`, `message`, `file`, `line`, `column`, `start` e `end` (posições
dentro de `file`), e opcionalmente `expected` e `observed`. Campos novos
podem aparecer; nenhum destes some nem muda de sentido.

## Códigos de saída

| Código | Quando |
|---|---|
| `0` | Deu certo |
| `1` | O programa tem erros (`check`, `run`, `build`...), ou uma nota de `calyx eval` ficou abaixo de `--min` |
| `2` | Uso errado: opção desconhecida, argumento que falta, arquivo que não existe, casos de um eval que não batem com o grafo |
| `3` | A execução falhou (o diário guarda o que terminou: `calyx resume`) |
| `4` | A execução espera uma mensagem (`receive`): `calyx deliver` e `calyx resume` |
| `5` | Outro processo está rodando essa execução (diário no PostgreSQL) |

## Contrato com as tools (MCP)

O que um servidor MCP recebe e devolve para funcionar com a Calyx:

- No `_meta` de `tools/call`: `calyx/idempotency_key` (texto) numa escrita
  com chave, e `calyx/requires` (lista de árvores de condição) numa
  chamada com precondições. Os operadores das árvores estão na
  [spec, seção 11.2](spec/calyx.md).
- Respostas de erro (`isError`) cujo texto começa com `PreconditionFailed:`,
  `Timeout:`, `Unavailable:`, `RateLimit:` ou `Network:` têm o sentido que a
  spec dá.
- Chaves e prefixos novos podem aparecer, e um servidor que não os conhece
  continua funcionando. Nenhum dos atuais muda de sentido.

## Como uma mudança incompatível entra

1. **A linguagem:** a construção antiga continua aceita, com um aviso que
   diz o que usar no lugar, por pelo menos uma versão menor. Depois, vira
   erro. Os dois passos aparecem no CHANGELOG.
2. **O programa compilado:** quando uma mudança no compilador altera o hash
   de algum exemplo, a release diz isso nas notas, e quem atualiza mantém
   o binário anterior até as execuções dele terminarem.
3. **O diário:** um formato novo vem com a leitura do antigo, e com um
   diário guardado da versão anterior em `tests/journals/`.

## O que falta para a 1.0

- Validar com modelos de verdade ([roteiro](evaluation/modelos-reais.md)).
- A spec e o tutorial também em inglês.
- Guardar um diário de cada release em `tests/journals/` (o primeiro é o
  da 0.37.0).
