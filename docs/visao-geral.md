# Calyx: visão geral do projeto

*Resumo e começo rápido: [README.pt.md](../README.pt.md) (em inglês: [README.md](../README.md)).*


Calyx é uma linguagem de programação **graph-native** para agentes de IA.

## O problema

> **Colocar agentes de IA em produção exige escrever à mão uma infraestrutura difícil (paralelismo, retentativas, recuperação de falhas, consistência de estado, controle de custo, rastreamento), e é exatamente nesse código escrito à mão que os agentes quebram.**

Um agente real faz dezenas ou centenas de chamadas de LLM e de tools, muitas em paralelo, às vezes ao longo de horas ou dias, e algumas mudam o mundo (enviam e-mail, fazem pagamento, editam código). Hoje, quem constrói isso enfrenta seis problemas:

| Problema | O que acontece hoje | Evidência |
|---|---|---|
| **Fluxo escondido** | No ReAct e no AutoGen, o controle está dentro do texto do LLM ou da conversa; não dá para inspecionar nem garantir nada | [Papers](discovery/02-papers.md) |
| **Paralelismo feito à mão, e errado** | O programador escreve `parallel` ou `async`, e o framework erra | No código do AgentSPEX, o `parallel` roda em sequência e os ramos perdem o estado ([Papers](discovery/02-papers.md)) |
| **Agentes concorrentes corrompem estado** | Dois agentes leem, pensam por segundos e escrevem; um apaga o trabalho do outro | Sem proteção, 97,5% das execuções concorrentes violam regras de negócio; sistemas multiagente falham em 41–87% dos benchmarks ([SVBE](discovery/10-svbe.md), [concorrência](discovery/07-escalonamento-e-concorrencia.md)) |
| **Proteger com trava é lento** | Travar durante o raciocínio do LLM bloqueia todo mundo | Latência P95 de 5 s para 29 s ([SVBE](discovery/10-svbe.md)) |
| **Falhas custam caro e duplicam efeitos** | O processo cai no meio; recomeçar repete chamadas pagas ou envia o e-mail de novo | No Temporal, o determinismo depende de disciplina e a idempotência é só recomendação ([Temporal](discovery/05-temporal.md)) |
| **Custo e contexto explodem em produção** | O agente entra em laço, a conversa estoura a janela, a conta chega alta | Bibliotecas Python não analisam o grafo antes de rodar ([Papers](discovery/02-papers.md)) |

## A proposta

**Você escreve o que o agente faz, como um grafo. A linguagem garante o resto.**

- **Antes de rodar**, o compilador verifica, em até 1 segundo: teto de custo, se a conversa cabe na janela do modelo, se todo efeito perigoso tem política, se dois ramos não disputam o mesmo recurso, se todo laço termina.
- **Ao rodar**, o runtime deriva sozinho o que hoje se escreve à mão: o paralelismo, a retomada depois de uma queda sem pagar de novo, a garantia de não enviar nada duas vezes, e o rastreamento de custo por passo.

```
graph research(topic: Text) -> Text:
    limits threads 8, budget 2 USD

    plan = claude(split_topic(topic))
    findings = for each q in plan.questions:   # paralelismo derivado, sem "parallel"
        agent claude:
            tools [web_search]
            max_turns 10
            task investigate(q)
            on turn_limit: final_answer
            on stuck: final_answer

    return claude(write_report(topic, findings))
```

A sintaxe **parece Python e se comporta como uma linguagem funcional**: cada linha `nome = ...` é um passo do grafo, valores não mudam, e quem decide a ordem de execução são as dependências, não a ordem das linhas.

A analogia mais próxima é o **SQL**: você declara o que quer, e o banco decide como executar, paralelizar e se recuperar. A Calyx tenta fazer isso para agentes.

**Para quem:** times que colocam agentes em produção com efeitos reais (dinheiro, mensagens, código), e **agentes que escrevem agentes**: com verificação rápida e erros estruturados, um agente de IA pode escrever código Calyx e corrigi-lo sozinho.

**O que ela não resolve:** a qualidade do raciocínio do modelo e dos prompts; decidir qual agente construir; regras de negócio de sistemas externos além das precondições declaradas.

**Por que uma linguagem, e não uma biblioteca:** as garantias dependem de analisar o programa inteiro antes de rodar. Uma biblioteca não consegue impedir que se chame o relógio dentro do workflow ou que se envie um e-mail duas vezes. O preço é a adoção, bem mais difícil que a de uma biblioteca.

**Comparação com Python, LangGraph e Temporal:** [`docs/evaluation/comparacao.md`](evaluation/comparacao.md). Em 6 pontos de queda do fluxo de reembolso, a Calyx não duplica nenhum pagamento nem e-mail sem código de recuperação; Temporal e LangGraph chegam ao mesmo resultado só com o cuidado manual que a documentação recomenda (sem ele, erram 2 a 3 dos 6). Dos 14 bugs de estado que a Calyx pega antes de rodar, pyright e mypy pegam 2.

**No LIMBO** (benchmark de efeitos duplicados de outros autores): [`docs/evaluation/limbo.md`](evaluation/limbo.md). Com as tools como são, a Calyx empata com os melhores modelos (76% de efeito único, contra 74–79%); quando toda escrita aceita chave, 100%, sem nenhuma duplicata.

**O que ainda não está provado:** a hipótese central foi testada só no papel ([teste no papel](discovery/04-teste-no-papel.md)). As perguntas de pesquisa da [hipótese](discovery/01-hipotese.md) só se respondem com uma implementação.

## Estado do projeto

O **discovery** está concluído (35 decisões fechadas). Na implementação, estes marcos estão concluídos:

- **M0:** estrutura do repositório.
- **M1:** `calyx check` para o subconjunto inicial.
- **M2:** `calyx run`. O runtime executa o grafo de ponta a ponta, com chamadas reais de modelo e tools via MCP.
- **M3:** diário. Uma execução interrompida continua sem refazer nenhuma chamada concluída.
- **M4:** paralelismo derivado do grafo, com limites e prioridade pelo caminho crítico.
- **M5:** `agent`, `loop`, `match`, `if` e `try`. O ciclo ReAct funciona com o Gemini.
- **M6a:** escritas externas seguras: chave de idempotência, políticas para `write once` de resultado incerto, precondições conferidas pela tool e `after`.
- **M6b:** sandboxes. O agente trabalha numa cópia do repositório, com empréstimos `reads`/`edits` verificados e snapshots para desfazer e retomar.
- **M6c:** entidades: estado entre execuções, uma mudança por vez por chave, cada mensagem aplicada uma vez.
- **M7:** camada pura: `def`, `true`/`false`, listas por compreensão, `in` e funções embutidas.
- **M8:** `receive`. Uma execução espera dias por uma mensagem (uma aprovação, por exemplo) sem servidor nenhum, e continua de onde parou.
- **M9:** `rounds` e `race`. Agentes debatem em rodadas, com os de cada rodada em paralelo e uma barreira no fim; estratégias correm entre si, a primeira que passa na condição vence e as outras param.
- **M10:** roteador de modelos. O modelo mais barato responde primeiro; só quando a resposta não passa numa verificação o pedido sobe para um modelo mais caro.

Na medida Q2, o compilador pega 30 de 45 bugs de estado antes de rodar, e 39 de 45 nunca causam dano. A Calyx se instala como um binário só, e `calyx build` gera executáveis autocontidos (D35). Princípios do projeto: **compilar para código nativo, rodar rápido e verificar um programa em até 1 segundo**, para que um agente de IA possa verificar a cada mudança.

## Como instalar

Um binário só, sem dependências: não precisa de Rust, de compilador C nem de bibliotecas (decisão D35). Linux (x86_64 e ARM), macOS (Intel e Apple Silicon) e Windows (x86_64, sem WSL).

```sh
curl -fsSL https://raw.githubusercontent.com/daltonfontes/calyx/main/install.sh | sh
```

No Windows, no PowerShell:

```powershell
irm https://raw.githubusercontent.com/daltonfontes/calyx/main/install.ps1 | iex
```

O script baixa o binário da última versão em [Releases](https://github.com/daltonfontes/calyx/releases), confere o SHA-256 e instala em `~/.calyx/bin`. `CALYX_VERSION=v0.1.0` escolhe uma versão; `CALYX_INSTALL` troca a pasta.

**Programas como executáveis.** `calyx build` gera um executável que roda um grafo, com o programa e o `calyx.toml` dentro. Quem recebe o arquivo não precisa instalar nada:

```sh
calyx build examples/research.clyx          # gera ./research (~5 MB)
./research --topic "energia solar no Brasil"
./research --help                           # mostra os parâmetros do grafo
```

Os comandos das tools (servidores MCP) rodam na pasta do executável, então leve junto o que eles usam (no exemplo, a pasta `tools/`).

## Como compilar e testar

Só para quem desenvolve a Calyx. Requisitos: Rust (stable) e um compilador C.

```sh
make test     # testes do compilador (Rust) e do runtime (C); precisam de python3
make lint     # rustfmt + clippy
cargo run -p calyx-cli -- check examples/research.clyx --ir --time
```

## Como rodar um programa

```sh
# Sem rede e sem chave: os modelos devolvem respostas falsas no formato do tipo do prompt.
cargo run -p calyx-cli -- run examples/research.clyx --fake-models --topic "energia solar no Brasil"

# Um agente que pesquisa (ciclo ReAct) e revisa a própria resposta:
cargo run -p calyx-cli -- run examples/agent.clyx --fake-models --question "vantagens das baterias de sódio"

# Um agente de código numa sandbox (cópia do repositório); o original não muda:
cargo run -p calyx-cli -- run examples/fix.clyx --fake-models --repo examples/sample_repo --issue "average([2, 4, 6]) devolve 6"

# Memória entre conversas (uma entidade por usuário, em .calyx/entities/):
cargo run -p calyx-cli -- run examples/memory.clyx --fake-models --user ana --text "Moro em Recife"

# Aprovação humana: a execução para e espera (estado `waiting`), sem servidor:
cargo run -p calyx-cli -- run examples/approval.clyx --fake-models --request "reembolso de 300"
cargo run -p calyx-cli -- deliver <id> Approval Approved
cargo run -p calyx-cli -- resume <id> --fake-models      # ou `calyx tick`, num cron

# Escritas externas seguras: reembolso com precondições e e-mail que nunca sai duas vezes:
cargo run -p calyx-cli -- run examples/refund.clyx --fake-models --request R1 --order A100 --message "chegou quebrado"

# Com um modelo de verdade (os exemplos usam gemini-3.5-flash-lite):
export GEMINI_API_KEY=...      # nunca no código nem no calyx.toml
cargo run -p calyx-cli -- run examples/research.clyx --topic "energia solar no Brasil"
```

**Paralelismo sem escrever paralelismo.** Chamadas que não dependem umas das outras rodam ao mesmo tempo, até o limite `limits threads N` do grafo (8 por padrão), e as do caminho crítico saem primeiro. `--deterministic` roda uma por vez, sempre na mesma ordem; o resultado é o mesmo nos dois modos.

Cada parâmetro do grafo vira uma opção (`--topic`). O resultado vai para a saída padrão; o rastro (uma linha por passo e por chamada, com tempo e tokens) vai para a saída de erro, e some com `--quiet`.

**Diário e retomada.** Toda execução grava cada chamada concluída num diário, em `.calyx/runs/<id>/`. Se o processo cair, ou uma chamada falhar de vez, a execução continua de onde parou, sem pagar de novo pelo que já terminou:

```sh
calyx runs                 # lista as execuções e o estado de cada uma
calyx resume <id>          # continua; chamadas já no diário vêm dele
calyx replay <id>          # reexecuta só a partir do diário, sem chamar nada
```

**Modelos.** O runtime fala o formato de API da OpenAI, aceito por Gemini, NVIDIA, OpenAI, OpenRouter, Groq e Ollama. Identificadores `gemini-*`, `gpt-*` e `nvidia/*` já têm provedor embutido; outros se configuram no `calyx.toml`.

**Escritas externas.** Uma tool que escreve declara o que o runtime precisa para não repetir nem perder o efeito: `idempotency_key` para `write`; `on_uncertain` (`pause`, `accept_loss` ou `verify(...)`) para `write once`, aplicada quando não se sabe se a chamada aconteceu; `checks` para precondições `requires`, que a própria tool confere sobre o estado atual. Com `on_uncertain pause`, a execução para e uma pessoa decide: `calyx resume <id> --uncertain done|retry|failed`, ou `done=<resposta>` quando a tool devolve algo que o programa usa. Uma escrita em lote declara `batch itens`: se ela cai no meio, o `verify` acha os itens já aplicados e a Calyx manda só os que faltam.

**Sandboxes.** Um parâmetro `Sandbox` é um diretório; a execução trabalha numa cópia, em `.calyx/runs/<id>/sandboxes/`. As tools pedem a sandbox emprestada (`reads` ou `edits`), e a ordem entre os passos sai desses empréstimos. Uma chamada que falha é desfeita; uma execução retomada encontra a sandbox como o diário a deixou.

**Entidades.** Uma `entity` guarda estado entre execuções, um por chave (por exemplo, a memória de cada usuário). `ask` pergunta, `send` muda; as mudanças de uma chave são aplicadas uma por vez, mesmo com várias execuções ao mesmo tempo, e cada mensagem uma vez só.

**Tools.** Cada tool roda num servidor MCP (decisão D34), declarado no `calyx.toml` ao lado do programa. O exemplo usa uma busca falsa ([`examples/tools/fake_search.py`](../examples/tools/fake_search.py)); para usar uma busca real, troque o comando:

```toml
[tools.web_search]
command = ["python3", "tools/fake_search.py"]   # relativo ao calyx.toml
```

| Pasta | Conteúdo |
|---|---|
| `compiler/calyx-syntax` | Fonte, diagnósticos estruturados, lexer e parser |
| `compiler/calyx-check` | O verificador e a geração da representação intermediária |
| `compiler/calyx-ir` | Representação intermediária (o template do grafo) |
| `compiler/calyx-cli` | O comando `calyx` |
| `runtime/src` | O interpretador em C: valores, execução do grafo, novas tentativas, rastro |
| `runtime/rs` | A camada de E/S em Rust que o interpretador chama: modelos por HTTPS, tools por MCP, `calyx.toml`; e o verificador exposto ao C. Tudo sai numa biblioteca estática só |
| `tests/programs/` | Programas de teste com os diagnósticos esperados (`.expected`) e a representação intermediária esperada (`.ir`) |
| `tests/state_bugs/` | A medida Q2: workflows com um bug de estado conhecido cada, e quem o pega (compilador, runtime ou ninguém) |
| `editors/` | Suporte a editores: `vscode/`, a extensão do VS Code (cores da sintaxe e o `calyx lsp`, com diagnósticos, contorno, definição e hover) |
| `examples/` | Programas de exemplo. `research.clyx`, `agent.clyx`, `refund.clyx`, `fix.clyx`, `revisor.clyx`, `team.clyx` (um time de agentes em volta de um quadro de tarefas), `memory.clyx`, `approval.clyx`, `debate.clyx`, `race.clyx`, `router.clyx` e `atendimento.clyx` (atendimento ao cliente, juntando quase tudo) passam na verificação e rodam; `evals/` avalia um agente (`calyx eval`). Todos passam pelo `calyx check` (o teste `examples_check` confere), menos `readme/refund_unsafe.clyx`, que é recusado de propósito. `calyx.toml` e `tools/` configuram as tools dos exemplos |

## Referências

- Paper: [Calyx: A Compiler That Demands the Effect Contract in Agent Workflows](../paper/Calyx.pdf) (em inglês; fonte em [`paper/calyx.typ`](../paper/calyx.typ), gerado com `typst compile paper/calyx.typ paper/Calyx.pdf`).
- Especificação: [`docs/spec/calyx.md`](spec/calyx.md).
- Formalização: [`docs/paper/formal.md`](paper/formal.md), as regras de efeito e os teoremas, com o verificador exaustivo em [`bench/formal/model.py`](../bench/formal/model.py) e as provas mecanizadas em Lean em [`formal/Effects.lean`](../formal/Effects.lean).
- Avaliação: [`docs/evaluation/`](evaluation/), com a comparação contra LangGraph e Temporal, o estudo de bugs reais e o LIMBO.
- Benchmarks: [`bench/`](../bench/), todos os scripts que geram os números do paper, e os dados em `bench/results/`.

## Plano de implementação

[`docs/roadmap.md`](roadmap.md): marcos de implementação, começando por uma fatia vertical (parser → check → runtime) para provar o modelo de execução.

## Especificação

[`docs/spec/calyx.md`](spec/calyx.md): rascunho v0 da especificação, consolidando todas as decisões do discovery.

## Documentos de discovery

| Documento | Conteúdo |
|---|---|
| [Hipótese](discovery/01-hipotese.md) | A ideia central, o que a linguagem precisa garantir e como validar |
| [Papers](discovery/02-papers.md) | Leitura dos trabalhos de referência a partir de 8 perguntas |
| [Decisões](discovery/03-decisoes.md) | Decisões de design, com opções e recomendação |
| [Teste no papel](discovery/04-teste-no-papel.md) | 8 workflows reais usados para testar a hipótese |
| [Temporal](discovery/05-temporal.md) | Leitura do Temporal (execução durável) e impacto nas decisões de recuperação |
| [ReAct como ciclo](discovery/06-react-como-ciclo.md) | Como representar o laço de raciocínio e ação como o primeiro ciclo do grafo |
| [Escalonamento e concorrência](discovery/07-escalonamento-e-concorrencia.md) | Controle de concorrência entre agentes e escalonamento de grafos de tarefas |
| [Bend](discovery/08-bend.md) | Runtime paralelo e tipos afins do Bend, e o que se transfere para a Calyx |
| [Sintaxe](discovery/09-sintaxe.md) | Proposta de sintaxe testada com 9 programas em `examples/` |
| [SVBE](discovery/10-svbe.md) | Consistência de estado entre agentes concorrentes: validação semântica no momento do efeito |
| [Mapa da orquestração](discovery/11-mapa-orquestracao.md) | Onde a Calyx está na pilha de orquestração de agentes, e o que falta |
| [Arquitetura do runtime](discovery/12-arquitetura-runtime.md) | Compilador e runtime nativos com modelo de atores; princípio de rodar e compilar rápido |
| [Concorrência](discovery/13-concorrencia.md) | Os três problemas da concorrência (descobrir, executar, estado) e o modelo de concorrência da Calyx |
