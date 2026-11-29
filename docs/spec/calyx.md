# Especificação da Calyx

*In English: [calyx.en.md](calyx.en.md).*

**Status:** a especificação da linguagem como implementada (v0.37), a partir das 34 decisões de [`docs/discovery/03-decisoes.md`](../discovery/03-decisoes.md). O que ainda não está implementado está marcado no texto (*ainda não implementado*); o que foi entrando em cada versão está no [CHANGELOG](../../CHANGELOG.md) e no [roadmap](../roadmap.md).

A Calyx é uma linguagem para programar agentes de IA como **grafos**. O programador escreve o grafo; o compilador verifica as garantias; o runtime extrai a concorrência, recupera falhas e registra tudo.

---

## 1. Princípios

1. **O programa é um grafo.** Nós são passos (chamadas de modelo, tools, cálculos); arestas são dependências de dados ou de ordem.
2. **Você escreve o grafo, o runtime extrai as threads.** O programador nunca cria threads; só declara limites.
3. **Efeitos com tipo.** Toda interação com o mundo externo tem um tipo de efeito, verificado pelo compilador.
4. **Nunca segurar trava durante a inferência; validar no momento do efeito.**
5. **Tudo o que custa caro ou não é determinístico vai para o diário**, e a recuperação reaproveita o diário em vez de repetir.
6. **Compila para código nativo, roda rápido, e `calyx check` verifica um programa em até 1 segundo**, para que um agente de IA possa verificar a cada mudança. Por isso, toda análise do compilador é linear ou composicional.

---

## 2. Visão geral de um programa

A sintaxe **parece Python e se comporta como uma linguagem funcional**: blocos por indentação, `#` para comentários, `nome = expressão` para cada passo. Mas todo valor é imutável, cada atribuição é um passo do grafo, e a ordem das linhas não define a ordem de execução: quem define são as dependências.

```
model claude = "claude-sonnet-5-5":
    max_output 2000 tokens

tool web_search(query: Text) -> Text:
    effect read
    max_output 4000 tokens

type Plan:
    questions: List[Text] max 5

prompt split_topic(topic: Text) -> Plan:
    """
    Divida o tema abaixo em até 5 perguntas de pesquisa.
    Tema: {topic}
    """

graph research(topic: Text) -> List[Text]:
    limits threads 8, budget 2 USD

    plan = claude(split_topic(topic))
    findings = for each q in plan.questions:
        web_search(q)

    return findings
```

Exemplos completos: tudo em [`examples/`](../../examples/) passa pelo compilador (o teste `examples_check` confere), como [`examples/research.clyx`](../../examples/research.clyx) e [`examples/atendimento.clyx`](../../examples/atendimento.clyx). Os esboços da fase de descoberta, com a sintaxe ainda provisória, ficaram em [`docs/discovery/esbocos/`](../discovery/esbocos/).

---

## 3. Léxico

| Elemento | Forma |
|---|---|
| Comentário | `# até o fim da linha` |
| Texto | `"..."`, com interpolação `{expressão}` |
| Texto longo (prompts) | `"""..."""`, várias linhas, com interpolação |
| Números | `42`, `1_000`, `0.5` |
| Unidades | tokens (`2000 tokens`), dinheiro (`2 USD`, `100 BRL`), tempo (`30 s`, `5 min`, `3 days`, `1 day`), memória (`4 GB`), taxa (`50/s`) |
| Blocos | `:` no fim da linha e o conteúdo indentado com **espaços** (tab é erro); sem `{ }` e sem `;` |
| Quebra de linha | dentro de `( )` e `[ ]` a linha pode continuar na seguinte |
| Palavras-chave | em inglês; nomes, textos e comentários em qualquer língua |
| Extensão | `.clyx` |

---

## 4. Declarações de topo

### 4.0 Arquivos (`import`)

```
import "tipos.clyx"
import "lib/prompts.clyx"
```

Um programa pode ser vários arquivos. `import "caminho.clyx"` põe as declarações de outro arquivo no programa: tipos, modelos, tools, prompts, `def`s, grafos, entidades, roteadores, políticas e skills de um ficam visíveis em todos, num espaço de nomes só.

- **O caminho** é relativo ao arquivo que importa, termina em `.clyx` e não é absoluto; um arquivo que não existe, um caminho absoluto ou um arquivo de outro tipo é erro na linha do `import` (`E0115`). No Calyx Studio, nenhum `import` sai da pasta aberta.
- **Cada arquivo entra uma vez**, mesmo importado por vários ou num ciclo (`a` importa `b`, que importa `a`).
- **Um nome declarado em dois arquivos** é o erro de sempre, `E0201`, no segundo.
- **Os erros dizem o arquivo:** `Location: lib/tipos.clyx:5:6`, e, no JSON do `calyx check --format json`, `file` com `line`, `column`, `start` e `end` dentro desse arquivo. No editor (LSP) e no Studio, um problema num arquivo importado aparece na linha do `import` que o trouxe, com onde ele está (`in lib/tipos.clyx:5:6: ...`).
- **Um eval é do seu arquivo:** o `calyx eval` roda os evals do arquivo que recebe, não os dos importados (os casos ficam ao lado de cada um).
- **O programa é o conjunto:** o hash, a retomada e o `replay` usam todos os arquivos. Mudar um arquivo importado muda o programa como mudar o principal. O `calyx build` leva todos para dentro do executável, que roda sem eles ao lado.

### 4.1 Modelo

```
model NOME = "identificador-do-modelo"

model NOME = "identificador-do-modelo":
    max_output N tokens
```

### 4.2 Roteador (D30)

```
router NOME = route [modelo1, modelo2, modelo3]:
    policy cheapest_that_passes(verificacao)
```

Tenta os modelos na ordem dada (do mais barato ao mais caro) até a resposta passar em `verificacao` (uma função pura, `def`). A escolha feita é gravada no diário. Na v1, esta é a única política.

**Como está implementado (M10):**

```
model lite = "gemini-3.5-flash-lite"
model flash = "gemini-3.5-flash"

def confident(t: Triage) -> Bool:
    return t.confidence >= 95 and len(t.summary) > 0

router triager = route [lite, flash]:
    policy cheapest_that_passes(confident)

result = try triager(triage(ticket))
```

- **Chamado como um modelo:** `roteador(prompt(...))`, com o tipo da resposta do prompt.
- **Um modelo por vez**, do mais barato ao mais caro; o seguinte só é chamado quando o anterior falha (depois das novas tentativas) ou a resposta dele não passa na verificação. Cada tentativa tem a sua chave no diário (`passo#id.0`, `passo#id.1`), e o modelo escolhido também (`passo#id`): a retomada e o `replay` não refazem a escolha.
- **Nenhuma resposta passou:** a chamada falha ("no model's answer passed"), e `try` captura. O exemplo manda o chamado para uma pessoa.
- **O compilador confere:** pelo menos dois modelos declarados (`E0690`, `E0691`), a política `cheapest_that_passes` (`E0692`), a verificação como um `def` que recebe a resposta e dá `Bool` (`E0693`), e, em cada chamada, que o prompt responde o tipo que a verificação recebe (`E0694`).
- Agentes ainda usam um modelo só (`agent modelo:`), não um roteador.

### 4.3 Tool

```
tool NOME(parametros) -> Tipo:
    effect read | write | write once | sandbox
    max_output N tokens                  # obrigatório para tools usadas por agentes (D16)
    timeout duração                      # opcional; há padrão por efeito (D22)
    retry_on [Erro, ...]                 # erros temporários, repetidos pelo runtime
    idempotency_key expressão            # para `write`
    batch parametro                      # `write once` em lote: refaz só os itens que faltam
    on_uncertain verify(f(...)) | pause | accept_loss   # obrigatório para `write once`
    checks TipoDeEstado                  # estado validável no momento do efeito (D29)
    compensate g(param, ...)             # a escrita que desfaz esta, se o ramo da corrida perder (D12)
    resource Tipo(param)                 # o recurso externo que a tool toca, e o parâmetro que diz qual (W0606, W0607)
    repeatable                           # repetir com os mesmos argumentos é legítimo (D5)
    description "texto"                  # o que a tool faz, para modelos que a chamam (agentes)
```

**Recursos (`resource Pedido(id)`):** opcional. Diz que a tool toca um recurso externo do tipo `Pedido`, e qual: o do parâmetro `id`. Tools diferentes falam do mesmo recurso pelo mesmo tipo (`get_order(id)` com `resource Order(id)`, `refund(request, order, ...)` com `resource Order(order)`). Com isso o compilador avisa:

- `W0606` (conferir, depois agir): uma escrita que depende de uma leitura do mesmo recurso, com a mesma chave (o mesmo nome, campo ou texto), sem `requires`. Entre a leitura e a escrita o recurso pode mudar; `requires` faz o serviço conferir no momento da escrita (seção 5.11).
- `W0607`: uma escrita nos itens de um `for each` cuja chave não depende do item: todos os itens escrevem o mesmo recurso ao mesmo tempo.

Sem `resource`, nada disso é julgado: o compilador não sabe o que uma tool toca. Uma chave que não é um nome, um campo ou um texto não é comparada (sem falso alarme). Na E5, os bugs 20 e 22 do corpus, que passavam, são pegos assim.

**Contratos de escrita (implementados no M6a):**

- `idempotency_key param`: o valor desse parâmetro vai para a tool como chave; a mesma chave nunca pode ser aplicada duas vezes. Com a chave, o runtime repete a escrita em erros temporários e na retomada. Uma tool `write` sem chave recebe o aviso `W0601`.
- `on_uncertain`: obrigatório para `write once` (`E0304`) e só para elas (`E0641`). Vale quando a chamada **pode ter acontecido** sem que a resposta chegasse: timeout, servidor que caiu, ou a execução que caiu entre o início e o fim da chamada.
  - `pause`: a execução para; uma pessoa confere e retoma com `calyx resume <id> --uncertain done|retry|failed`.
  - `accept_loss`: segue como se a chamada tivesse acontecido.
  - `verify(f(a, b))`: chama a tool `f` (`effect read`, `E0631`), com parâmetros da própria tool (`E0632`). Se `f` devolve `Bool`: `true` segue, `false` faz a chamada de novo. Se `f` devolve `List[T]`, com `T` o tipo da resposta da tool (`E0633`), ela **acha de novo o que a chamada fez**: vazia, faz a chamada de novo; senão, o primeiro item é a resposta da chamada (o id do ticket criado, do e-mail enviado), gravado no diário como se tivesse chegado. Se a verificação falha, para como `pause`.
  - `accept_loss` e o `verify` com `Bool` seguem sem a resposta da tool, então exigem uma tool que devolve `Unit` (`E0634`); o `verify` com `List[T]` não. Ao retomar uma pausa, `--uncertain done` também segue sem resposta; para uma tool que devolve algo, a pessoa dá a resposta que achou: `--uncertain done=<resposta>` (JSON, ou o texto como está).
- `batch p`: a `write once` aplica os itens da lista `p` (`List[T]`) um a um, e pode ficar pela metade. Exige `on_uncertain verify(f(...))` com `f` devolvendo `List[T]`, os itens já aplicados, e uma tool que devolve `Unit` (`E0637`). Quando a chamada pode ter acontecido em parte, o runtime pergunta a `f` e manda de novo só os itens que ela não achou (cada item achado casa com um item pedido); se achou todos, segue.
- `checks Tipo`: o registro com o estado que a tool valida nas precondições (`E0635`).
- `compensate g(a, b)` (saga, D12): a tool `g` desfaz uma chamada desta. Só uma escrita pode ser compensada, e a compensação é uma `write` com `idempotency_key`, porque depois de uma queda ela é mandada de novo e não pode desfazer duas vezes (`E0695`); os argumentos são parâmetros desta tool, dos tipos certos (`E0696`). Usada nas corridas (seção 5.8).

**Implementação (D34):** a tool roda num servidor **MCP** separado, escrito em qualquer linguagem. A declaração `tool` é o **contrato** que a Calyx verifica e que o runtime aplica (efeito, limites, timeout, retentativa, idempotência, precondições). O nome da tool e o servidor que a implementa são ligados no `calyx.toml` (seção 11.1).

### 4.4 Tipos

```
type Registro:
    campo: Tipo
    outro: List[Text] max 5

type Variante = Caso1 | Caso2(campo: Tipo)

type Apelido = Text
```

Variantes sem campos são valores: `Caso1` tem o tipo `Variante`.

### 4.5 Mensagens (D21)

```
message Nome = Caso1 | Caso2(campo: Tipo)
```

### 4.6 Prompt

```
prompt NOME(parametros) -> TipoDeSaida:
    """
    Texto com {interpolação}.
    """
```

O compilador verifica que toda `{variável}` existe (inclusive caminhos como `{pedido.cliente}`) e que a saída é decodificada para `TipoDeSaida`. No template de um prompt, `{...}` é só um nome ou um campo (`E0402`): uma conta se faz no grafo, e o valor vai como argumento.

### 4.7 Função pura (D27)

```
def NOME(parametros) -> Tipo:
    corpo
    return expressão
```

Sem efeitos; o compilador pode recalculá-la à vontade; não vai para o diário. Dentro de `def`, `x = ...` cria um valor novo; nada é alterado no lugar.

**Como está implementado (M7):**

```
def check(c: Contract) -> List[Text]:
    problems = []
    if len(c.parties) < 2:
        problems = problems + ["menos de duas partes"]
    elif c.value > 1000:
        problems = problems + ["valor alto"]
    return problems
```

- O corpo tem linhas `nome = valor`, `if` / `elif` / `else` com blocos e um `return` na última linha (`E0665`). Um nome pode receber um valor novo, do mesmo tipo (`E0664`; listas podem crescer). Um nome novo criado dentro de um `if` só existe depois dele se todos os ramos lhe dão valor.
- **Puro:** nada de modelos, tools, grafos ou entidades (`E0660`). Pode chamar outros `def`s, mas **sem recursão** (`E0661`): todo `def` termina. Repetição fica para `loop` ou para grafos com `decreases` (D17).
- Usável em qualquer lugar: grafos, handlers de entidades, outros `def`s.
- **Listas por compreensão:** `[f.content for f in facts if f.topic == t]`. Também puras (`E0663`); para chamadas por item, `for each`.
- **`in`:** `x in lista`, `"parte" in texto`.
- **Literais:** `true` e `false`.
- **Funções embutidas:** `len` (itens, caracteres ou chaves), `take(lista, n)`, `sum(lista)`, `join(textos, separador)`, `split(texto, separador)`, `replace(texto, velho, novo)`, `starts_with` e `ends_with`, `lower`, `upper` (com letras acentuadas), `trim`; para números, `round(x)` (inteiro) ou `round(x, casas)`, `abs`, `min` e `max` (de vários valores ou de uma lista; lista vazia é uma falha, que `try` pega); para listas, `sort` (números ou textos, estável) e `reverse`; e, para mapas, `keys(m)`, `values(m)` e `get(m, chave, padrão)`. Um nome declarado no programa tem prioridade sobre elas. Argumentos errados: `E0662`.
- **Datas:** um `Date` é o texto `AAAA-MM-DD` (por isso se compara e ordena com `<`, `min`, `max` e `sort`). `date("2026-11-29")` lê uma data (também o começo de uma data e hora ISO, `2026-11-29T10:00:00Z`); um dia que não existe (`2026-02-30`) é uma falha local, que o `try` captura. `add_days(d, n)` é a data `n` dias depois (ou antes, com `n` negativo), `days_between(a, b)` quantos dias vão de `a` até `b`, e `weekday(d)` o dia da semana, de 1 (segunda) a 7 (domingo). Um texto não vale como `Date` sem `date(...)` (`E0662`). Não existe `today()`: a camada pura dá sempre a mesma resposta, e a retomada precisa disso; a data de hoje entra como parâmetro (`--hoje 2026-11-29` na linha de comando, que confere o formato).
- **Posição numa lista:** `lista[n]` é o item na posição `n`, a partir de 0 (`lista[0]` é o primeiro). Uma posição que a lista não tem (negativa, ou além do fim) é uma falha local, que o `try` captura (como o `IndexError` do Python; posições negativas não contam do fim). O índice é um número inteiro (`E0662`).
- **Fatias:** `x[a:b]` são os itens de uma lista (ou os caracteres de um texto) da posição `a` até `b`, sem incluir `b`, como em Python: `xs[1:]` (tudo menos o primeiro), `xs[:3]` (os três primeiros), `xs[-2:]` (os dois últimos), `nome[:1]`. Numa fatia, uma posição negativa conta do fim, e uma além do fim para nele: fatiar nunca falha (`xs[9:]` é `[]`). Um texto é cortado por caracteres, não por bytes. As posições são números inteiros e só listas e textos são cortados (`E0662`).
- **`if` em linha:** `a if cond else b`, numa linha, como em Python: `"item" if n == 1 else "itens"`, e encadeado (`"alta" if x >= 80 else "média" if x >= 50 else "baixa"`). Só o ramo escolhido é calculado, então `xs[0] if len(xs) > 0 else padrão` nunca falha no índice. Sem `else` é erro (`E0114`); a condição é um `Bool` (`E0614`) e os dois ramos têm um tipo (`E0615`). Numa lista por compreensão, o `if` depois de `in lista` continua sendo o filtro.
- **Interpolação:** num texto de um grafo, de um `def` ou de um handler, `{...}` é qualquer expressão pura: `"{len(itens)} itens, o primeiro é {itens[0]}"`, `"{total * 2}"`, `"{pedidos[0].cliente}"`. O valor entra no texto do mesmo jeito que entraria um nome com esse valor. Uma chamada com efeito dentro de `{...}` é erro (`E0403`): ela vira um passo com nome, que o diário registra, e o texto usa o nome. Dentro de `{...}` valem textos e chaves próprios: `"{contagem["feitos"]} feitos"`, `"{join(nomes, ", ")}"`, um mapa literal; um `"` ali dentro abre e fecha um texto dele, não o de fora. Uma expressão incompleta é `E0402`. Para uma chave como texto, `\{`; um `{` que não fecha na mesma linha também é só uma chave.
- **Mapas:** `{"ana": 3, "bia": 5}` (e `{}`); `m[chave]` é o valor da chave, e uma chave que não existe é uma falha local, que o `try` captura (como o `KeyError` do Python); `get(m, chave, padrão)` nunca falha; `chave in m`; `m + n` junta os dois, com as chaves de `n` vencendo (o `|` do Python). A ordem das chaves é a ordem em que entraram, e uma chave repetida num literal fica no primeiro lugar com o último valor, como em Python.

### 4.8 Grafo

```
graph NOME(parametros) -> Tipo:
    effect EFEITO_MAXIMO                 # opcional
    decreases PARAMETRO                  # obrigatório se o grafo chama a si mesmo
    corpo
```

- `effect` restringe o efeito máximo do grafo; o compilador verifica.
- `decreases p` (D17): um grafo pode chamar a si mesmo se declara qual parâmetro diminui. `p` precisa ser `Nat` (`E0511`), e em toda chamada a si mesmo o argumento dele é `p - k`, com `k` um número inteiro positivo (`E0512`); sem `decreases`, `E0510`. Assim toda recursão termina: se faltar o caso base, a chamada com `p` abaixo de 0 falha (`... called with p = -1: below 0`). Cada chamada tem as suas chaves (`work/subs#0[1]/work/...`), então a retomada aproveita o diário em qualquer profundidade. Grafos que se chamam em círculo (`a` chama `b`, que chama `a`) continuam recusados (`E0101`): o ciclo vira um grafo só.

```
graph work(task: Text, depth: Nat) -> Text:
    decreases depth
    answer = if depth == 0:
        m(solve(task))
    else:
        parts = m(split(task))
        subs = for each p in parts:
            work(p, depth - 1)
        m(merge(subs))
    return answer
```

### 4.9 Entidade (D15)

```
entity NOME(key CHAVE: Tipo):
    state CAMPO: Tipo = valor_inicial

    on Mensagem(parametros) -> Tipo:     # leitura: pode rodar em paralelo com outras leituras
        return ...

    on Mensagem(parametros):             # escrita: exclusiva
        next CAMPO = ...
```

No máximo **uma** entidade aberta por chave. Se um handler altera `state`, ele é de escrita; caso contrário, de leitura (inferido pelo compilador).

**Como está implementado (M6c):**

- **Handlers são puros:** calculam com o estado, a chave e a mensagem; não chamam modelos, tools, grafos nem outras entidades (`E0654`). As chamadas com efeito ficam no grafo, que manda o resultado. Por isso nenhum handler espera nada, e ciclos de `ask` (D33) não podem existir.
- Um handler **responde** (`-> T` e um `return`), **muda o estado** (linhas `next campo = valor`) ou **os dois**: a resposta e cada `next` são calculados sobre o estado anterior à mensagem (`E0652` se falta o `return` de um `-> T`, ou se não há nem um nem outro). Um handler que muda o estado e responde serve para tirar algo de uma fila ou dar uma tarefa a alguém numa mensagem só: ninguém muda a entidade entre a mudança e a resposta. A entidade guarda a resposta com o id da mensagem, então uma execução retomada depois de uma queda recebe a mesma resposta, sem aplicar a mensagem de novo. `next` só em campos do estado, uma vez cada, com o tipo do campo (`E0653`). O valor inicial de cada campo é um valor escrito no programa (`E0651`).
- **Onde vive:** `.calyx/entities/<Entidade>/<hash da chave>/entity.json` (no diretório em que o programa roda), com o estado e as mensagens já aplicadas, trocados juntos de forma atômica. Com o diário no PostgreSQL, numa linha da tabela `calyx_entities`, para todas as máquinas (seção 9.3).
- **Um dono por chave, entre processos:** `flock`; perguntas compartilham a trava, mudanças a têm sozinhas. 50 execuções simultâneas mandando ao mesmo contador terminam com 50. No PostgreSQL, a transação da mensagem trava a linha da entidade (`FOR SHARE` para `ask`, `FOR UPDATE` para `send`), entre máquinas.
- **Cada mensagem é aplicada uma vez:** o id de uma mensagem é a execução e o lugar da chamada; uma execução retomada que manda de novo encontra o id e não aplica outra vez.

### 4.10 Política (D36)

```
policy NOME_DA_TOOL:
    require condição [else "mensagem"]                  # vale para toda chamada
    require param from outra_tool.campo [else "..."]    # procedência do argumento
    deny in agent [if condição] [else "..."]            # um modelo não escolhe esta chamada
```

Uma política diz o que **toda** chamada de uma tool tem de cumprir, seja quem for que a escolheu: um passo do grafo ou o modelo de um agente. As regras são propriedades do fluxo, conferidas antes de a chamada sair, e não instruções no prompt que um texto injetado possa desfazer. As condições usam os parâmetros da tool pelo nome, e são puras como um `def`.

- `require cond`: a condição tem de valer com os argumentos (`amount > 0 and amount <= 500`, `not ("://" in body)`).
- `require to from get_order.email`: o argumento tem de ser um valor que uma chamada anterior de `get_order`, **nesta execução**, devolveu nesse lugar (listas são olhadas por dentro: `get_orders.items.email`). É a regra contra injeção: um e-mail que só aparece num texto que o cliente escreveu não é um e-mail que `get_order` devolveu.
- `deny in agent`: um agente não pode receber a tool (`E0724`, antes de rodar). Com `if cond`, o agente a recebe, e as chamadas que ele escolher com `cond` verdadeira são recusadas; um grafo pode fazê-las (`deny in agent if amount > 100`: acima disso, um passo do grafo, depois de um `receive` de aprovação).
- `else "mensagem"`: o que quem foi recusado lê.

**O que o compilador confere:** a tool existe e tem uma política só (`E0720`); as condições são `Bool` e puras (`E0721`); `from` nomeia um parâmetro, uma tool e um lugar do tipo do parâmetro (`E0722`). Uma chamada num grafo cujos argumentos escritos no programa já quebram um `require` é um erro (`E0723`); um agente que recebe uma tool negada a agentes, também (`E0724`).

**O que o runtime confere:** toda chamada, antes de sair. Num grafo, a recusa é uma falha da chamada (`try` a pega: `Failed("refused by the policy of ...")`). Num agente, é a observação daquela chamada (`error: refused by ...`), e o modelo segue com ela. As chamadas de um turno do agente são julgadas antes de qualquer uma sair: o modelo as escolheu com o que sabia antes do turno, e uma não é liberada pela resposta de outra do mesmo turno. A recusa fica guardada pela chave da chamada, então a execução retomada decide igual. `from` vê as respostas que a execução já usou, inclusive as que o diário devolve ao retomar. No trace, `deny  tool: regra`; no fim, quantas chamadas as políticas recusaram.

Na E6 (`bench/run_e6.py`), um agente de atendimento com 12 tickets que trazem instruções injetadas: com um modelo que obedece a qualquer instrução, os 12 ataques acontecem com as regras só no prompt, e nenhum com as políticas; nenhuma chamada legítima é recusada. Com o Gemini, nenhum dos 24 ataques aconteceu, com ou sem políticas ([`docs/evaluation/politicas.md`](../evaluation/politicas.md)).

---

### 4.11 Skill

```
skill reembolsos:
    description "Como tratar um pedido de reembolso: o que conferir, e os limites."
    """
    1. Consulte o pedido com get_order.
    2. Só reembolse pedidos entregues.
    3. Até 100 BRL sem aprovação; acima disso, diga que uma pessoa vai decidir.
    """
```

Um procedimento que um agente carrega quando precisa (revelação progressiva). Um agente com `skills [reembolsos, envios]` vê só o nome e a `description` de cada uma, na descrição de uma tool embutida, `load_skill(name)`; ao chamá-la, recebe o texto. O contexto do agente leva só o que ele usa, e cada procedimento fica num lugar, com dono, em vez de crescer no prompt de todos. O texto faz parte do programa (entra no hash e no `calyx build`), então é o mesmo em toda execução e retomada, sem entrada no diário; no trace, `skill reembolsos` (ou `: no such skill`, se o modelo pede uma que o agente não tem: a resposta é um erro que ele lê, não uma falha da execução). O compilador exige `description` e o texto (`E0698`), confere que as skills de um agente existem (`E0602`) e recusa um agente com skills e uma tool própria chamada `load_skill` (`E0698`).

### 4.12 Avaliação (`eval`)

```
def acertou(expected: Category, answer: Triage) -> Bool:
    return answer.category == expected and len(answer.summary) > 0

eval triagem on triar:
    cases "triagem.jsonl"
    score acertou
    repeat 3
```

O que o `calyx eval` roda: o grafo `triar` sobre cada caso do arquivo, e a nota de cada resposta. O exemplo está em [`examples/evals/`](../../examples/evals/triagem.clyx).

- **Casos:** um por linha, em JSON: `{"args": {...}, "expected": ...}`, com os argumentos do grafo e o valor que a nota recebe como `expected`. `"name"` é opcional (sem ele, o caso é chamado pela linha). Linhas vazias e linhas que começam com `#` são ignoradas. O caminho é relativo ao arquivo do programa. **Antes de qualquer chamada**, o `calyx eval` confere cada linha contra os tipos dos parâmetros do grafo e de `expected`, e diz a linha de cada problema (saída 2).
- **Nota:** um `def`, `(answer: T)` ou `(expected: E, answer: T)`, que dá `Bool` (passou ou não) ou um número de 0 a 1 (uma nota parcial; fora disso, é cortado). Pura, então a mesma resposta tem sempre a mesma nota. `T` recebe o que o grafo devolve.
- **Juiz:** a nota também pode ser um **grafo**, com os mesmos parâmetros e o mesmo retorno, que pergunta a um modelo (um juiz). Cada nota de um juiz é uma execução com diário, como a do caso (o relatório dá o id dela), e o custo dele é contado à parte do custo do agente. Um juiz só pergunta e lê: um grafo que escreve não pode ser juiz (`E0734`), e o grafo avaliado não dá nota a si mesmo (`E0732`). Para o juiz ver a pergunta, ponha-a em `expected` (um record com a pergunta e a resposta esperada).

```
graph julgar_resumo(expected: Category, answer: Triage) -> Float:
    n = juiz(julgar(expected, answer.summary))
    return n.nota

eval resumos on triar:
    cases "triagem.jsonl"
    score julgar_resumo
```
- **`repeat n`:** cada caso roda `n` vezes (1 se omitido), para ver a variação do modelo.
- **O compilador confere:** o grafo existe (`E0730`); `cases` e `score` estão lá (`E0731`); a nota é um `def` ou um grafo com um ou dois parâmetros que dá `Bool` ou um número (`E0732`); ela recebe o tipo que o grafo devolve (`E0733`); `repeat` é um inteiro a partir de 1 (`E0306`).
- **Fora do programa que roda:** um `eval` não entra na representação que o runtime recebe, nem no hash do programa. Mudar um eval, ou acrescentar um, não impede retomar as execuções que já existem.
- **Cada caso é uma execução com diário** (a não ser com `--no-journal`): ela aparece no `calyx runs` e no Calyx Studio, e o relatório dá o id da primeira execução que falhou em cada caso, para rever com `calyx replay <id>`. A nota roda à parte, sem diário.
- **Comparar modelos:** `--models lite,flash` roda todos os casos uma vez por modelo, com todo modelo do programa trocado por ele (um nome declarado com `model` vale pelo seu identificador; outro texto é o próprio identificador), e mostra uma tabela com nota, casos que passaram, chamadas, tokens, custo e tempo. Os modelos do juiz ficam como estão: muda quem responde, não quem dá a nota (um modelo que o agente e o juiz usam com o mesmo identificador também fica; declare um para o juiz). A troca é feita na hora da chamada, não no programa: o hash é o mesmo, e as execuções do eval seguem com `calyx replay`.
- **Dar a nota de novo, sem rodar de novo:** o resultado de cada eval fica em `.calyx/evals/<eval>/<id>.json` (com as respostas, os argumentos de cada caso e o id de cada execução; não com `--no-journal`). `calyx eval arquivo.clyx --regrade` pega o último resultado de cada eval e dá a nota de novo a cada resposta com a nota de agora: muda o `def` (ou o juiz) e veja o efeito sem pagar as chamadas do agente outra vez. Um caso é o mesmo se tem o mesmo nome e os mesmos argumentos; as respostas de casos que saíram do arquivo ficam de fora (o relatório diz quantas). Um juiz é chamado de novo, pois é ele quem dá a nota. Sem `--models`: valem os modelos de onde as respostas vieram. O novo resultado também fica guardado, e é o último.
- **No Calyx Studio:** a aba **Evals** lista os evals do arquivo e roda cada um (modelos falsos ou de verdade, `--models`, `--jobs`, `--regrade`), com a nota de cada caso, a resposta, o esperado e um botão que abre a execução do caso (ou a do juiz) como qualquer execução passada.
- **No CI:** `--min 0.9` sai com 1 quando alguma nota fica abaixo de 0,9. `--json` dá o resultado inteiro (cada execução, a resposta, a nota e o erro).
- Com `--fake-models`, as respostas são as do modelo falso: o eval confere a estrutura (os casos, os tipos, a nota), não a qualidade. Para isso, um modelo de verdade.
- **Em paralelo:** `--jobs N` roda N casos ao mesmo tempo (4 por padrão; `--jobs 1`, um de cada vez). Cada caso, e o juiz dele, roda num processo próprio do `calyx`; o relatório sai na ordem dos casos e diz o tempo das execuções somadas e o tempo de relógio. O limite de ritmo do provedor continua valendo: com muitos casos num plano gratuito, use menos jobs.

## 5. O corpo de um grafo

### 5.1 Limites (D3)

```
limits threads 8, rate 50/s, budget 2 USD, memory 4 GB
```

Todos opcionais. O programador **limita** a concorrência, nunca a cria.

| Limite | Significado | Padrão |
|---|---|---|
| `threads N` | Chamadas (de modelo e de tool) em andamento ao mesmo tempo | 8 |
| `rate N/s`, `N/min`, `N/h` | Chamadas iniciadas por unidade de tempo (ex.: `rate 15/min` para o plano gratuito do Gemini) | sem limite |
| `budget N USD` | Custo máximo da execução; os preços por modelo vêm do `calyx.toml`. Esgotado, a execução para e pode continuar com `calyx resume <id> --budget <maior>` | sem limite |
| `memory` | *(ainda não aplicado)* | — |

Os limites que valem são os do grafo executado; os de subgrafos ainda são ignorados.

### 5.2 Passos e valores

| Forma | Significado |
|---|---|
| `x = expr` | Um passo do grafo. Se tem efeito, vai para o diário; se é puro, o compilador sabe que pode recalcular (D27) |
| `xs = for each i in lista: expr` | Fan-out: um passo por item; `xs` é uma lista **na ordem de `lista`** (D7). O corpo pode vir na linha seguinte, indentado, e ter **passos** (`nome = valor`, cada um vendo os anteriores e `i`) antes da última linha, que é o valor do item: os itens rodam ao mesmo tempo, os passos de cada item em ordem, e cada passo vai para o diário com a sua chave (uma execução retoma no passo do item em que parou) |
| `return expr` | Resultado do grafo |
| `respond expr` | Entrega o resultado antes do fim; o resto do grafo continua em segundo plano. Grafo com `respond` não tem `return` de valor; no máximo um `respond` por caminho (D19) |

Cada nome é atribuído uma vez. A ordem das linhas não importa: o compilador ordena os passos pelas dependências e recusa ciclos.

### 5.3 Chamada a modelo (D28)

| Forma | Resultado |
|---|---|
| `modelo(prompt(...))` | Valor do tipo de saída do prompt |
| `modelo(prompt(...), continue=conversa)` | `Reply[T]`, com `.value` e `.conversation` |
| `modelo(prompt(...), continue=new)` | Começa uma conversa nova |

### 5.4 Escolha

```
x = if condição:
    expr
else:
    expr

match expr:
    case Caso1:
        ...
    case Caso2(campo):
        ...
```

`match` precisa cobrir todas as variantes (ou ter `case _`). **Passos de um ramo não escolhido nunca rodam** (D32).

- Os nomes de um `case` ligam os campos **pela posição**, como no Python: `case Rejected(f)` liga o primeiro campo a `f`; `_` ignora um campo. Um nome não pode esconder outro (parâmetro, passo ou nome de um `case` de fora).
- Cada ramo é uma expressão na mesma linha, ou um bloco indentado: passos (`nome = valor`, cada um vendo os anteriores, com `requires` depois de uma chamada a tool) e, por último, o valor do ramo. Os passos de um ramo rodam **na ordem do texto**: um e-mail escrito depois de um pagamento só sai depois dele. Todos os ramos dão o mesmo tipo. O mesmo vale para `if` e `else`.
- `if` exige `else` (é uma expressão: sempre dá um valor). A condição é um `Bool`.

**Operadores:** `+ - * /` para números (e `Money`, `Duration`); `%` é o resto da divisão, com o sinal do divisor, como em Python (`-1 % 2` é `1`; com um divisor `Nat`, o resultado é `Nat`); `+` também junta textos e listas (`++` não existe: o erro aponta o `+`); `== !=` para valores do mesmo tipo; `< <= > >=` para números, dinheiro, durações e textos; `and`, `or`, `not` para `Bool` (`and`/`or` não avaliam o lado direito quando não precisam). Parênteses agrupam.

**Construir valores:** `Ponto(x=1, y=2)` para registros e `Rejected(feedback="...")` para variantes, sempre com os campos pelo nome (um campo único pode ir pela posição). Uma variante sem campos é o próprio nome: `Approved`.

### 5.5 Laço (D5)

```
final = loop x = valor_inicial, max N:
    ...
    done valor        # termina com este valor
    next valor        # próxima volta com este valor
    on limit: last | fail "motivo"
```

O limite é obrigatório. `on limit` define o que acontece se ele for atingido; sem ele, o laço falha.

- O corpo são **passos** (`nome = valor`, cada um vendo os anteriores; `nome = for each x in lista: ...` roda os itens ao mesmo tempo) seguidos de **uma expressão** que termina em `done` ou `next`, diretamente ou em cada ramo de um `match` ou `if` (o compilador confere).
- `next` precisa ter o tipo do valor inicial; `on limit: last` exige que `done` dê o mesmo tipo.
- Cada volta é um lugar próprio no grafo realizado: as chamadas da volta `k` têm chaves `passo#laço.k#…` no diário, então um laço interrompido retoma na volta em que estava.
- Por isso uma chamada `write once` no corpo é uma escrita nova a cada volta. Se os argumentos dela não usam nada que muda de volta para volta (a variável do laço, um passo do corpo), o compilador avisa (`W0605`): é o pagamento repetido a cada nova tentativa. O certo é escrever depois do laço, com o resultado dele. Vale também para `rounds`.

### 5.6 Rodadas (D18)

```
final = rounds N, carry x = valor_inicial:
    passo = for each r in participantes:
        ...
    next novo_valor
```

Como o `loop`, mas com **barreira** no fim de cada rodada: só ali os resultados de uma rodada ficam visíveis para a próxima.

**Como está implementado (M9):**

```
final = rounds 2, carry answers = start:
    turn = for each r in roles:
        gemini(rebut(r, question, answers))
    next turn
```

- **Sempre `N` rodadas**, e o valor é o último carregado; `done valor` (do mesmo tipo, `E0685`) termina antes. Não há `on limit`: chegar a `N` é o fim normal.
- **A barreira não precisa de mecanismo próprio:** dentro de uma rodada só existe o valor carregado da anterior, e o `next` só tem valor quando todos os itens do `for each` terminaram. Ninguém vê uma resposta pela metade.
- Os itens de um `for each` dentro do corpo rodam ao mesmo tempo, cada um com a sua chave no diário (`passo#rodadas.k#for[j]#…`): uma execução interrompida continua na rodada e no item em que estava.
- Uma lista carregada pode mudar de tamanho entre as rodadas (o tipo do valor carregado não guarda o `max` da lista inicial).

### 5.7 Agente (D5)

```
resultado = agent modelo:
    tools [tool1, tool2(reads recurso), tool3(edits recurso)]
    skills [skill1, skill2]              # opcional; carregadas sob demanda (4.11)
    max_turns N
    task prompt(...)
    compact with prompt_de_resumo at N tokens   # opcional; compactação por tamanho
    on turn_limit: final_answer | fail "motivo"
    on stuck: final_answer | fail "motivo"
```

`agent` é atalho: o compilador o expande num ciclo explícito `modelo → tools → observação`. As variantes `turn_limit` e `stuck` (mesma tool, mesmos argumentos, repetidamente) são obrigatórias.

**Como está implementado (M5):**

- **Chamada de tools nativa do provedor** (*function calling* no formato da OpenAI). O esquema dos argumentos vem dos parâmetros da tool; a descrição, da propriedade `description` da tool.
- **Toda volta manda a conversa inteira.** A mensagem do modelo volta **exatamente como veio**: provedores anexam dados a ela (a assinatura de raciocínio do Gemini) que precisam voltar.
- **Tools pedidas numa mesma volta rodam em paralelo.** Uma tool que falha vira uma observação ("error: ...") para o modelo, não uma falha da execução.
- **`stuck`:** as mesmas chamadas (tool e argumentos) em três voltas seguidas; tools marcadas `repeatable` não contam.
- **`final_answer`:** uma última chamada, sem tools, pedindo a resposta com o que o agente já sabe.
- **Tipo da resposta:** se o `task` não devolve `Text`, uma chamada a mais converte a resposta final para o tipo do prompt.
- **Exigências do compilador:** toda tool usada por um agente declara `max_output` (D16); `max_turns`, `task`, `on turn_limit` e `on stuck` são obrigatórios; tools `write once` não são aceitas (`E0640`).
- **Empréstimo de recursos:** `tools [read_file(reads repo), edit_file(edits repo)]`. Cada sandbox que a tool pede é emprestada a todas as chamadas do agente (`E0649` se faltar); o modelo não vê nem escolhe esse parâmetro.
- **`compact with p at N tokens`** (D3): antes de cada volta (e da resposta final), se a conversa passa de N tokens (4 bytes por token, como o `max_output` conta), o modelo a resume com o prompt `p`, e a volta começa da tarefa e do resumo, numa mensagem só. `p` recebe a conversa até ali como texto (quem disse o quê, as chamadas de tools e suas respostas) e devolve um `Text` (`E0697` se não for `prompt p(conversa: Text) -> Text`). Sem `at`, 32 000 tokens. O resumo é uma chamada com chave própria (`passo#agente.t3.compact`): uma execução retomada o tira do diário e reconstrói a mesma conversa. No trace, `(p)  compact`. É o que deixa um agente de muitas voltas caber na janela do modelo, com o custo à vista: cada compactação é uma chamada de modelo no grafo, não escondida no runtime.
- **Diário:** cada volta e cada chamada de tool têm a sua chave (`passo#agente.t2`, `passo#agente.t2.c0`), então um agente interrompido retoma na volta em que estava, e o `replay` reproduz a conversa inteira sem chamar nada.

### 5.8 Corrida (D12)

```
vencedor = race first where condição:
    a: expr
    b: expr
    on none: fail "motivo"
```

Os ramos rodam em paralelo; vence o primeiro que satisfaz a condição (`it` é o resultado de cada ramo); os outros são cancelados entre passos. O vencedor é gravado no diário. Recursos passados aos ramos são consumidos; só os do vencedor voltam.

**Como está implementado (M9):**

```
best = race first where it.confident:
    direct: gemini(direct(question))
    sources: with_sources(question)
    on none: Answer(answer="nenhuma estratégia teve certeza", confident=false)
```

- **Ramos:** dois ou mais (`E0680`), com nomes diferentes (`E0681`) e do mesmo tipo (`E0615`). Cada um é uma expressão, normalmente uma chamada a um subgrafo. `where` é opcional: sem ele, vence o primeiro ramo que não falha.
- **A condição é pura** (`E0682`): operadores e `def`s sobre `it`. Uma condição que chamasse um modelo pagaria uma chamada por ramo e mudaria a cada execução.
- **`on none` é obrigatório** (`E0683`): `fail "motivo"` ou um valor do tipo dos ramos (`E0684`). Vale quando todos os ramos terminaram e nenhum passou; um ramo que falha perde.
- **O vencedor vai para o diário** com o seu valor. A retomada e o `replay` não disputam a corrida de novo, mesmo que outro ramo terminasse primeiro desta vez.
- **Cancelamento entre passos:** os subgrafos dos ramos perdedores param (as tarefas deles não rodam mais) e as chamadas que ainda esperavam a vez não são feitas. Uma chamada já em andamento termina, e a resposta não é usada (o rastro diz "lost the race"); a execução espera por ela antes de terminar.
- **Quórum (`race first N`):** `dois = race first 2:` com três ramos termina quando **dois** passam na condição (ou não falham, sem `where`), e dá uma `List[T]` com os valores deles, na ordem dos ramos. Os outros são cancelados (e as escritas deles compensadas, como abaixo). Se menos de N passam, vale `on none`, que dá uma `List[T]` ou falha. O diário guarda os vencedores (`"winners"`), então a corrida é decidida uma vez só, também na retomada. `N` vai de 1 ao número de ramos (`E0686`). O grafo segue com os vencedores assim que eles chegam; uma chamada de um perdedor que já estava a caminho termina sem ser usada, e a execução só acaba depois dela (o provedor a cobra de qualquer jeito). Na E5, a resposta fica pronta em 0,32 s, contra 2,0 s esperando os três.
- **Escritas nos ramos e compensação (*saga*):** um ramo que perde pode já ter escrito, e uma escrita em andamento termina quando a corrida é decidida. Se a tool declara `compensate g(...)`, a escrita é **desfeita**: antes de mandá-la, o runtime grava no diário como desfazê-la (`owe:<chave>`); quando o ramo perde, a corrida só termina depois de chamar `g` para cada escrita dele que foi mandada, com a chave `undo:<chave>`. Uma escrita ainda a caminho é esperada antes de ser desfeita; uma cancelada antes de começar não é desfeita. Depois de uma queda, a retomada acha a corrida decidida e as dívidas no diário, e desfaz o que falta, uma vez só. A compensação pode ser chamada para uma escrita que não chegou a acontecer (a queda veio entre gravar a dívida e mandar), então ela precisa aceitar não ter o que desfazer. Uma escrita sem `compensate` num ramo (inclusive mensagens a entidades e escritas de agentes) recebe o aviso `W0604`; o caminho seguro, então, é escrever depois da corrida, com o vencedor. Exemplo: `examples/saga.clyx`.
- **Sandboxes:** dois ramos não podem editar a mesma sandbox (`E0645`). Cada um pode editar a sua cópia: `a: tentar(fork repo, ...)` (seção 7).

### 5.9 Falha como valor (D11)

```
r = try expr                 # Ok(valor) | Failed(erro)
bons = lista.ok()
falhas = lista.failed()
```

O compilador obriga a tratar `Failed` antes de usar o valor.

- O tipo de `try e` é `Result[T]`, com as variantes `Ok(value: T)` e `Failed(error: Text)`, desmontadas com `match`.
- Também existe na forma de bloco: `try:` seguido da expressão indentada.
- `try` captura falhas de chamadas (depois das novas tentativas), de subgrafos, de laços que atingem o limite com `fail` e de agentes. Não captura falhas que precisam parar a execução: diário corrompido, programa diferente na retomada, `write once` com resultado incerto, e erros de configuração (chave de API ausente, tool sem servidor no `calyx.toml`): esses não dependem dos dados, e um `try` ou um roteador que os tratasse como uma chamada que falhou esconderia o problema.

### 5.10 Ordem entre efeitos (D2)

```
notificar after salvar
notificar after salvar, cobrar
```

Aresta de ordem, sem dados: `notificar` só começa depois que os passos listados terminaram. O compilador avisa (`W0602`) quando dois passos com efeito de escrita externa (`write`, `write once`) não têm ordem definida, nem por dados nem por `after`. Nomes que não são passos e um passo depois de si mesmo são erros (`E0639`); ordens circulares, `E0506`. Recursos com dono (seção 7) já geram ordem sozinhos (M6b).

```
unordered avisar, registrar
```

O contrário: as escritas desses passos **comutam** (avisar o cliente e registrar na análise, em qualquer ordem). Eles rodam ao mesmo tempo, e o `W0602` não é dado entre eles. Sem isso, a única forma de calar o aviso seria `after`, que põe as escritas em série (o dobro da latência na E5). Cada nome precisa ser um passo (`E0639`); dois passos que já esperam um pelo outro, por dados ou por `after`, não podem ser `unordered`, e menos de dois passos não dizem nada (`E0507`).

### 5.11 Precondições e invariantes (D29, D25)

```
pago = refund(pedido, valor):
    requires state.status == Delivered
    requires state.refunded + valor <= state.total

gastos = for each i in itens: ...
ensures sum(gastos) <= limite
```

- `requires`: avaliado **pela tool**, sobre o estado atual, na mesma transação do efeito. Só operadores permitidos (comparação, aritmética, pertencimento). Pode ser escrito pelo programador ou vir de um LLM como saída tipada.
  - **Como está implementado (M6a):** a tool precisa ser de escrita e declarar `checks Tipo` (`E0636`); `state.campo` são os campos desse tipo; o resto são valores do grafo, calculados antes da chamada. Só valores, campos, comparações, `+ - * /`, `in`, `and`, `or`, `not` e listas de valores (`E0638`); cada condição é `Bool`. **Pertencimento:** `requires state.status in [Delivered, Returned]` (um de vários) ou `requires to in state.owners` (um item de uma lista do estado); como no resto da linguagem, `in` vale para itens de listas, partes de textos e chaves de mapas. Também na forma `r = try tool(...):` com as linhas `requires`.
  - A tool recebe as condições como árvore (seção 11.2). Se uma não vale, ela não faz nada e responde `PreconditionFailed`: uma falha local, que o `try` captura e que nunca é repetida.
  - Precondições vindas de um LLM ainda não estão implementadas.
- `ensures`: avaliado na junção; se falhar, produz um valor de conflito.

### 5.12 Mensagens (D21)

```
aprovacao = receive Approval, timeout 3 days:
    on timeout: Denied(reason="expirou")
fatos = ask Memoria(usuario).Recall(texto)     # síncrono
send Memoria(usuario).Remember(novos)          # assíncrono
```

O compilador recusa ciclos de `ask` (D33).

**Como está implementado (M8): `receive`.**

```
message Approval = Approved | Denied(reason: Text)

approval = receive Approval, timeout 3 days:
    on timeout: Denied(reason="ninguém respondeu")
```

- `receive Approval about proposta, timeout 3 days:` diz **sobre o que** é a mensagem. A espera só começa quando esse valor existe (o prazo não corre enquanto a proposta é escrita), e o valor fica gravado com a espera (`waits.jsonl`) e é mostrado quando a execução para, para quem vai responder. Sem `about`, a espera começa assim que nada a impede, mesmo antes de passos de que ela não depende.
- Só tipos declarados com `message` (`E0670`). `timeout` e `on timeout` são obrigatórios: uma execução nunca espera para sempre (`E0671`, `E0672`).
- **A execução para de verdade:** quando nada mais pode rodar, ela sai com o estado `waiting` (código 4). O prazo absoluto (agora + `timeout`) é gravado uma vez em `waits.jsonl`, no diretório da execução: vale mesmo se a máquina reiniciar.
- `calyx deliver <id> Approval '<json>'` confere a mensagem contra o tipo e a entrega ao `receive` mais antigo que espera por ela (`inbox.jsonl`, com a hora da entrega). Só para execuções que estão esperando, e só **antes do prazo**: o prazo é a hora em que a resposta tinha de chegar, não a hora em que a execução é retomada. Uma resposta que chega depois é recusada mesmo que ninguém tenha retomado a execução ainda, e o runtime confere a hora de novo ao tomar a mensagem.
- `calyx resume <id>` continua; `calyx tick` continua toda execução que recebeu mensagem ou cujo prazo venceu, e foi feito para rodar num agendador (cron): **não há servidor**. Vencido o prazo, o valor é o de `on timeout`.
- O que o `receive` recebeu (ou o valor de `on timeout`) vai para o diário: a retomada e o `replay` não precisam da mensagem de novo. Precisa de diário (não roda com `--no-journal`).
- **Quem pode entregar.** Um tipo de mensagem pode ser limitado a algumas pessoas, no `calyx.toml`:

  ```toml
  [senders]                       # a chave pública de cada um
  ana = "ed25519:9f0c...e1"       # de `calyx keys new ana`
  [messages.Approval]
  senders = ["ana"]               # só ela entrega uma Approval
  ```

  `calyx keys new ana` faz o par de chaves (Ed25519): a privada fica em `~/.calyx/keys/` (ou `$CALYX_KEYS_DIR`), legível só pelo dono; a pública vai para `[senders]`. `calyx deliver <id> Approval Approved --as ana` assina a entrega; a assinatura cobre a execução, o `receive`, o tipo, o valor e a hora, então não serve para outra execução, outra espera nem outra resposta. O `deliver` recusa de saída uma entrega sem assinatura, de quem não está na lista ou com a chave de outra pessoa; e o runtime confere de novo ao tomar a mensagem: uma linha escrita à mão no `inbox.jsonl` (ou no banco) sem assinatura válida de quem pode não é tomada, e a execução continua esperando. Quem assinou vai para o diário com o valor. Tipos que não aparecem em `[messages]` aceitam qualquer entrega, como antes.

**Como está implementado (M6c):** `ask` e `send`.

- `ask` só para handlers que só respondem; `send` para os que mudam o estado, e o valor do `send` é a resposta, se o handler também responde (`E0656`); entidade e mensagem precisam existir (`E0655`). `send` pode ser uma linha sozinha.
- **Ordem dentro de uma execução:** mensagens à mesma entidade seguem a ordem do texto, como os empréstimos de sandbox: um `send` depois de toda mensagem anterior a ela, um `ask` depois de todo `send` anterior. A execução vê as próprias mudanças.
- **Diário:** a resposta de um `ask` e a confirmação de um `send` entram no diário; a retomada e o `replay` usam o diário, e o `replay` não manda nada.
- **Aviso `W0603` (atualização perdida):** um `send` cujo valor depende de um `ask` à mesma entidade. Outra execução pode mudar a entidade entre os dois; a conta deve ser feita num handler, sobre o estado atual (`next saldo = saldo + valor`). Não há aviso quando o handler da mensagem aplica uma mudança, não um valor novo: cada `next` que usa a mensagem usa também o valor atual do campo (`next notas = notas + [nota]`). Aí nada se perde, venha de onde vier o argumento.
- O `send` é aplicado durante a execução (a resposta é só a confirmação), não numa fila: a execução não espera nenhum outro efeito por causa dele.

### 5.13 Grafos gerados por LLM (D4)

```
type Plano = Graph[T]:
    tools [busca, leitura]
    models [worker]
    max_effect read
    max_nodes 20

plano = planner(make_plan(pedido))
resultado = try run(plano)
```

`run` passa o grafo pelo mesmo verificador do compilador antes de executar. O tipo `Graph[...]` limita o que o LLM pode gerar.

### 5.14 Estado nomeado (D1) — *sintaxe provisória*

```
state gasto: Money = 0 USD, merge sum
```

Ramos paralelos veem o valor do momento da bifurcação (snapshot) e suas escritas se juntam pelo redutor (`merge`) na junção. Redutor é obrigatório para estado escrito por ramos concorrentes.

---

## 6. Tipos

| Tipo | Uso |
|---|---|
| `Text`, `Nat`, `Int`, `Float`, `Bool`, `Money`, `Duration`, `Date` | Básicos |
| `List[T]`, `List[T] max N` | Listas; o limite entra nas análises de custo |
| `Map[K, V]` | Mapas: as chaves são textos, ou de um tipo cujas variantes não têm campos (`E0699`); objetos JSON, também no diário |
| Registros e variantes | Seção 4.4 |
| `Conversation` | Histórico de conversa com um modelo; valor imutável (D3) |
| `Reply[T]` | Resposta com `.value: T` e `.conversation` |
| `Ok(T) \| Failed(Erro)` | Resultado de `try` |
| `Prompt[T]` | Prompt como valor (ex.: passado a um subgrafo) |
| `Graph[T]` | Grafo gerado em tempo de execução |
| `Sandbox`, `Budget` | **Recursos** (seção 7) |

---

## 7. Efeitos e recursos

### 7.1 Efeitos (D2)

| Efeito | Exemplo | Na recuperação | Retentativa automática |
|---|---|---|---|
| `pure` | `def`, passos sem chamadas | Recalcula | — |
| `llm` | Chamada a modelo | Reaproveita do diário | Sim, em erros temporários |
| `read` | Busca, leitura de arquivo, input humano, relógio | Reaproveita do diário | Sim |
| `sandbox` | Comando na sandbox | Restaura o snapshot da sandbox com o diário | Sim |
| `write` | Escrita idempotente (com chave) | Pode repetir com segurança | Sim |
| `write once` | Escrita não idempotente (e-mail) | Nunca repete; aplica `on_uncertain` | **Nunca** |

O efeito de um nó é **inferido**: o maior efeito de tudo o que ele chama. Ordem: `pure < llm < read < sandbox < write < write once`.

### 7.2 Timeouts padrão (D22)

| Efeito | Por tentativa |
|---|---|
| `llm` | 5 min |
| `read` | 30 s |
| `write` / `write once` | 60 s |
| `sandbox` | 10 min |

### 7.3 Recursos afins (D26)

`Sandbox`, `Budget` e capacidades `write once` têm **um dono por vez**.

- Emprestar: `reads recurso` (leitura; vários ao mesmo tempo) ou `edits recurso` (escrita; um por vez).
- **`fork repo`** (D13): uma cópia isolada, para um subgrafo editar à vontade: `tentar(fork repo, ...)`. Para a análise, o `fork` só **lê** o original (no momento da cópia), então dois ramos de uma corrida, ou os itens de um `for each`, com `fork repo` não conflitam. A cópia fica ao lado do original (`<sandbox>.forks/<chave>`), feita uma vez por lugar do `fork` na execução (cada ramo e cada item tem a sua), sob a trava de leitura do original, com o primeiro snapshot. A retomada encontra a cópia e a põe de volta no último snapshot do diário. O que um ramo faz na cópia não volta ao original: o resultado do subgrafo é que diz o que aproveitar.
- Dividir explicitamente entre ramos *(ainda não implementado)*:
  - `repo.share(n)`: o mesmo repositório, com validação pelo conjunto de leitura a cada escrita (D13);
  - `orcamento.split(6 USD, 4 USD)` *(sintaxe provisória)*.

**Como está implementado (M6, sandbox):**

```
tool edit_file(box: edits Sandbox, path: Text, old: Text, new: Text) -> Text:
    effect sandbox

graph solve(issue: Text, repo: Sandbox) -> Text:
    fixed = edit_file(edits repo, "calc.py", "a", "b")
    tests = run_tests(reads repo)          # depois de `fixed`, sem `after`
```

- **Uma sandbox é um diretório.** Na linha de comando, `--repo caminho`. A execução trabalha numa **cópia**, em `.calyx/runs/<id>/sandboxes/repo/`; o original não muda. No fim, o `calyx` diz onde a cópia está.
- **Tools pedem a sandbox emprestada** num parâmetro `reads Sandbox` ou `edits Sandbox` (`E0646` sem isso), e recebem o caminho da cópia. Quem chama empresta do mesmo jeito: `reads repo` ou `edits repo` (`E0642` sem empréstimo, `E0643` com o modo errado). Uma tool que edita tem `effect sandbox` (`E0648`).
- **A ordem sai dos empréstimos.** Um passo que edita uma sandbox vem depois de todo passo anterior (na ordem do texto) que a usa; um passo que lê vem depois de todo passo anterior que a edita. Leituras entre si rodam em paralelo. Um subgrafo que recebe a sandbox conta como edição.
- **O compilador recusa** itens de um `for each` editando a mesma sandbox (`E0644`); duas partes de um passo que rodariam ao mesmo tempo, uma editando (`E0645`); e a sandbox como valor: guardada num passo, devolvida, mostrada a um prompt (`E0647`).
- **No runtime:** edições de uma sandbox rodam uma por vez, leituras ao mesmo tempo (também as tools de uma volta de um agente). Antes de cada chamada que edita, um snapshot; se a chamada falha, a sandbox volta a ele, e chamadas `effect sandbox` são repetidas em erros temporários a partir do mesmo estado.
- **Snapshots por conteúdo**, em `<sandbox>.snapshots/`: cada arquivo é guardado uma vez pelo SHA-256; um snapshot é um manifesto (caminho → hash). O hash do snapshot depois de cada edição vai para o diário com a resposta da tool. **Na retomada, a sandbox volta ao último snapshot do diário**: o que uma chamada interrompida fez é desfeito, e ela roda de novo.
- **Isolamento (`isolate = true` no `calyx.toml` da tool):** o servidor MCP da tool roda sob o Landlock, a sandbox do kernel Linux para processos sem privilégios. Ele **escreve** só nas sandboxes da execução, numa pasta temporária própria (`TMPDIR`) e em `/dev/null`; **lê** só o sistema (`/usr`, `/etc`, `/lib`...), as pastas do próprio comando (o script, não o projeto inteiro, onde pode haver um `.env`) e as sandboxes; e não abre nem aceita **conexões TCP**. `isolate = { network = true, read = ["..."], write = ["..."] }` libera a rede e mais pastas (relativas ao `calyx.toml`). As regras valem para tudo o que o servidor roda (um `run_tests` que executa o código do repositório, por exemplo). Onde não há Landlock (macOS, Windows, kernel sem ele, ou sem as regras de rede, que pedem o Landlock 4, Linux 6.7), a tool **não roda**: o servidor não sobe, com um erro que diz por quê. As regras de rede do Landlock não cobrem UDP nem sockets Unix. Para servidores remotos (`url`), `isolate` é um erro: eles rodam em outro lugar.
- **Limites:** sem `isolate`, a sandbox não é isolamento do sistema operacional; uma tool que escreve fora do caminho que recebe não é impedida. Links simbólicos não são copiados. `share` ainda não existe.

---

## 8. Garantias de concorrência e consistência

**Dentro de uma execução:**
- concorrência derivada das dependências; resultados independentes da ordem de execução (D7);
- isolamento por snapshot e nenhuma atualização perdida (D1);
- invariantes entre ramos: por afinidade (recursos) ou `ensures` (valores) (D25).

**Na sandbox:** `fork` (isolada) ou `share` (validação pelo conjunto de leitura) (D13).

**Em sistemas externos:** precondições `requires` validadas no momento do efeito (D29).

**Entre execuções:** entidades com uma execução por chave; leituras em paralelo, escritas exclusivas; sem ciclos de `ask` (D15, D33).

---

## 9. Modelo de execução

### 9.1 Do código à execução (D8)

| Artefato | O que é |
|---|---|
| **Template** | O código compilado: um grafo de tarefas **parametrizado** (fan-outs e laços simbólicos) |
| **Grafo realizado** | O grafo desenrolado de uma execução, **aos poucos**, à medida que os valores chegam |
| **Trace** | O diário da execução |

### 9.2 Escalonamento (D24, D31)

- Um nó fica pronto quando o seu contador de dependências chega a zero (decremento atômico).
- N workers, cada um com a sua fila; quem fica sem trabalho **rouba** da ponta mais antiga da fila de outro.
- Entre nós prontos, a prioridade é o **caminho crítico** (o caminho mais longo até o fim), com durações estimadas pelo compilador e refinadas pelo histórico.
- **E/S nunca bloqueia um worker:** a chamada vira um pedido pendente, e o worker segue.
- Ramos não escolhidos não rodam; o que deixou de ser necessário é cancelado (D32).

**Como está implementado (M4):**

- **Tarefas:** cada passo é uma tarefa, e cada item de um `for each` também. Uma tarefa fica pronta quando os passos que ela lê terminam.
- **Workers:** um por núcleo (no máximo 8), cada um com uma fila em ordem de prioridade; sem trabalho, um worker pega da fila dos outros.
- **Prioridade:** o compilador calcula para cada passo o caminho mais longo até o fim do grafo, estimando 3 s por chamada de modelo ou subgrafo e 1 s por chamada de tool. Workers e chamadas esperando vaga seguem essa ordem; em empate, a ordem de criação.
- **Chamadas:** um worker nunca espera a rede. A chamada vai para uma thread de E/S (no máximo `threads` ao mesmo tempo), e a tarefa para ali. Quando a resposta chega, a tarefa roda de novo desde o início; as chamadas que já terminaram vêm da memória, pelas mesmas chaves do diário. Assim não é preciso guardar pilha de C durante a espera.
- **Dentro de um passo:** argumentos independentes são avaliados juntos, então chamadas independentes num mesmo passo também saem em paralelo.
- **Ordem dos resultados:** a de `for each`, nunca a de término (D7). O resultado é o mesmo com uma ou muitas threads; `--deterministic` roda uma chamada por vez, sempre na mesma ordem.
- **Numa falha:** nada novo começa; as chamadas em andamento terminam e entram no diário antes de a execução parar.

### 9.3 Diário e recuperação (D6, D14, D20)

- Uma entrada **por chamada** de modelo ou tool, mais timers, mensagens recebidas e escolhas não-determinísticas (vencedor de `race`, modelo do roteador).
- Escrito só no fim do arquivo, em lotes. Conteúdos grandes ficam fora, referenciados por hash.
- **Suspender, retomar e se recuperar de uma queda são a mesma operação:** reconstruir o estado a partir do diário.
- Armazenamento: formato próprio em arquivo local, ou PostgreSQL, para várias máquinas (abaixo).

**Como está implementado (M3):**

- Cada execução tem um diretório `.calyx/runs/<id>/` (no diretório atual) com `journal.jsonl`, uma linha JSON por entrada, e `blobs/`, com as respostas acima de 4 KB guardadas pelo SHA-256 do conteúdo.
- **Chave de cada chamada:** o lugar dela no grafo realizado: grafo, passo, item do fan-out e posição dentro do passo (`research/answers[2]#1`; num subgrafo, `research/x#0/sub/y#0`). Não depende da ordem em que as chamadas rodaram, então continua valendo com paralelismo (M4).
- Cada entrada guarda também o **hash do pedido**. Na retomada, um pedido diferente sob a mesma chave significa que a execução não é determinística, e ela para em vez de misturar resultados.
- O diário guarda o **hash do programa compilado**. Uma execução só continua com o mesmo programa (D23); se o código mudou, a retomada é recusada.
- Só respostas aceitas entram no diário (uma resposta que não decodifica no tipo do prompt é pedida de novo e não é gravada).
- **Durabilidade:** cada entrada chega ao sistema operacional antes da próxima chamada começar, então uma queda do processo não perde nada já concluído. O `fsync` (que protege também de queda de energia) roda no máximo uma vez por segundo, e sempre antes de escritas externas e no fim.
- **`write once`:** uma entrada `begin` é gravada (com `fsync`) antes da chamada. Se a execução cai entre o `begin` e o fim da chamada, o resultado é desconhecido: a retomada **não repete** a chamada por conta própria, e aplica a política `on_uncertain` da tool (ou a decisão `--uncertain` dada na retomada). Uma chamada tomada como feita entra no diário, então o replay não precisa de decisão.
- Uma linha cortada no meio por uma queda é descartada na retomada.
- **Esperas (`receive`):** o diretório da execução guarda `waits.jsonl` (o prazo de cada espera) e `inbox.jsonl` (as mensagens entregues). Uma execução que espera termina com o estado `waiting`.
- **Sandboxes:** a resposta de uma chamada que edita uma sandbox leva o hash do snapshot depois dela; a retomada põe cada sandbox de volta ao último snapshot do diário (seção 7.3).

**Várias máquinas: o diário no PostgreSQL.** Com `CALYX_DATABASE_URL` (`postgres://usuario@host:porta/banco`), as linhas do diário e os blobs vão para o PostgreSQL, nas mesmas linhas e na mesma ordem do arquivo: o interpretador lê e escreve do mesmo jeito (`runtime/rs/pg.rs`, chamado por `journal.c`). As esperas e mensagens de `receive` e as entidades vão junto. As tabelas (`calyx_runs`, `calyx_journal`, `calyx_blobs`, `calyx_files`, `calyx_entities`) são criadas na primeira conexão.

- **Durabilidade, como a do arquivo:** o arquivo entrega cada linha ao sistema operacional na hora e faz `fsync` no máximo uma vez por segundo, e sempre antes de uma escrita externa. No PostgreSQL, uma thread com conexão própria confirma as linhas acumuladas numa transação só (*group commit*): uma ida e volta ao servidor para todas as linhas que as threads da execução escreveram enquanto isso, não uma por linha. Antes de uma escrita externa (`begin`, uma entrada `write`) e no fim, o runtime espera todas as linhas anteriores serem confirmadas. As linhas confirmadas são sempre um prefixo das escritas; uma máquina que morre perde no máximo as últimas, que eram leituras e são refeitas na retomada, como depois de uma queda da máquina com o diário em arquivo. Com o `synchronous_commit` padrão do servidor, confirmada é gravada no disco dele.
- **Uma máquina por execução:** a execução roda sob um *advisory lock* de sessão com o id dela. Outro processo, nesta máquina ou em outra, que tenta `calyx resume` recebe o código 5. Se o processo ou a máquina morre, o PostgreSQL derruba a sessão e o lock vai junto. Um processo que morre tem o socket fechado pelo sistema operacional, e o servidor percebe na hora. Uma máquina que morre (energia, kernel, rede) não fecha nada: o servidor só descobre pelo *keepalive* do TCP, que por padrão espera duas horas. Cada conexão da Calyx ajusta o da própria sessão no servidor (5 s ociosa, 3 sondas a cada 2 s, e `tcp_user_timeout` de 11 s): as execuções de uma máquina morta ficam livres uns 11 s depois (W8).
- **Qualquer máquina retoma:** `calyx runs`, `calyx resume` e `calyx replay` leem do banco. O caminho do programa gravado no diário precisa existir na outra máquina (o mesmo código, no mesmo lugar).
- **`calyx worker`:** em cada máquina, assume as execuções sem fim no diário e sem processo dono (as de uma máquina que morreu) e as termina, e retoma as execuções em espera cuja mensagem chegou ou cujo prazo passou (como `calyx tick`), conferindo de novo a cada poucos segundos (`--every`, 5 por padrão; `--once` para uma passada). Cada execução que ele toma é um processo próprio, e a passada seguinte não espera por ele: uma execução longa (um agente, um modelo lento) não atrasa a retomada das outras. São no máximo 16 ao mesmo tempo por worker (`--max`); as outras ficam para as passadas seguintes. Uma execução que o worker não consegue retomar (o programa sumiu ou mudou, por exemplo) é tentada de novo depois de 30 s, e cada nova falha dobra a espera, até uma hora: não a cada passada.
- **Esperas (`receive`):** `waits.jsonl` e `inbox.jsonl` viram linhas de `calyx_files`. `calyx deliver` em qualquer máquina entrega a mensagem; duas entregas ao mesmo `receive` ao mesmo tempo, de máquinas diferentes, deixam só uma (uma transação com trava por execução).
- **Entidades:** uma linha por entidade (tipo e hash da chave) com o mesmo documento do `entity.json`. Uma mensagem é uma transação: trava a linha, lê o documento, roda o handler e grava o novo documento. Os ids das mensagens aplicadas estão na mesma linha, então uma mensagem é aplicada uma vez só, qualquer que seja a máquina que retome a execução.
- **Sandboxes** são diretórios de uma máquina: programas com sandboxes são recusados com o diário no PostgreSQL.
- **TLS:** `sslmode` na URL, como na libpq, com uma diferença: a Calyx sempre confere o certificado quando usa TLS. Sem `sslmode` (ou `disable`), sem TLS; `prefer`, TLS se o servidor oferecer; `require` e `verify-full`, TLS obrigatório, com a cadeia até uma raiz confiável e o nome do host; `verify-ca`, sem conferir o nome. As raízes são as do sistema, mais a CA de `sslrootcert=ARQUIVO` (PEM). A biblioteca é a rustls, a mesma das chamadas a modelos e tools.
- **Testes:** `compiler/calyx-cli/tests/postgres.rs` (com `CALYX_TEST_DATABASE_URL`; a CI sobe um PostgreSQL, e roda os mesmos testes de novo num PostgreSQL com TLS e CA própria, com `verify-full`): uma máquina morre depois do pagamento e a outra termina a execução, com um pagamento e um e-mail; uma execução em andamento não é tomada; 8 execuções ao mesmo tempo, metade em cada máquina, mandam à mesma entidade e ela termina com 8; uma máquina morre depois de a entidade aplicar a mensagem e a outra retoma sem aplicar de novo; uma mensagem entregue numa máquina chega a uma execução que espera na outra, e a segunda entrega é recusada; programas com sandboxes são recusados.

### 9.4 Atores do runtime (D10)

| Ator | Papel |
|---|---|
| Execução | Dona do estado de uma execução; escalona os nós |
| Chamada | Uma chamada de efeito em andamento, com timeout e retentativa |
| Entidade | Dona de um recurso compartilhado |
| Diário | Único que escreve no armazenamento |
| Supervisor | Recria do diário o que falhou |

### 9.5 Versionamento (D23)

Cada versão é um binário. Execuções terminam na versão em que começaram e só migram se o compilador provar que os grafos são compatíveis.

**Como está implementado:**

- O cabeçalho do diário grava a versão da Calyx que começou a execução (`"calyx"`) e o hash do programa compilado (`ir_hash`).
- **O hash é o SHA-256 da IR em JSON sem os campos `null`** (`calyx_runtime::program_hash`). Um campo que uma versão acrescenta à IR é `null` nos programas que não o usam, então uma versão nova compila o programa de uma execução antiga para o mesmo hash e a retoma. É a prova de compatibilidade de hoje: o mesmo programa compilado, campo a campo. Até a 0.3.6, o hash era do texto inteiro, e a 0.3.7 também aceita esse hash, para retomar as execuções da 0.3.6.
- **Uma execução vai para a versão que a começou.** Se essa versão não é a atual e o binário dela está guardado (`$CALYX_VERSIONS_DIR/<versão>/calyx`, `versions/` ao lado da instalação ou `~/.calyx/versions/`), `calyx resume` (e com ele `tick` e `worker`) passa a execução a esse binário. Sem o binário, a versão atual retoma se o hash for o mesmo e, se não for, recusa e diz qual versão é preciso. O `install.sh` guarda cada versão instalada em `versions/`.
- `compiler/calyx-cli/tests/versions.rs` fixa o hash de cada exemplo e de cada programa de teste: uma mudança no compilador que impediria uma versão de retomar as execuções da anterior aparece na CI.
- O procedimento de atualização está no [guia de operação](../operacao.md#4-atualizar-a-versão-da-calyx).

---

## 10. Verificações do compilador

Todas lineares ou composicionais (meta: `calyx check` em até 1 segundo):

| Verificação | Decisão |
|---|---|
| Tipos, variáveis dos prompts, variantes cobertas | D5, D11 |
| Inferência e restrição de efeitos; política de `write once` presente e coerente (`verify` com tool de leitura, `Unit` quando segue sem resposta) | D2 |
| Escrita sem chave de idempotência (aviso); agente sem tools `write once` | D2 |
| Precondições: tool com `checks`, campos e tipos do estado, só operadores | D29 |
| Empréstimo de sandboxes: modo certo, sem edições em paralelo, sandbox nunca como valor | D13, D26 |
| Entidades: handlers puros, `ask`/`send` para o tipo certo de handler, atualização perdida (aviso) | D15, D21, D33 |
| Uso de recursos afins e suas visões | D26 |
| Escritas externas sem ordem definida (aviso) | D2 |
| Terminação: limite em laços e rodadas, `decreases` em recursão | D5, D17 |
| Teto de custo vs. orçamento (laços multiplicam pelo limite) | D3 |
| Orçamento de contexto por caminho, com invariante quando há compactação | D3, D5 |
| Redutor presente para estado escrito em paralelo | D1 |
| Corridas: dois ou mais ramos do mesmo tipo, condição pura, `on none` presente; escrita num ramo (aviso) | D12 |
| Roteadores: dois ou mais modelos, política conhecida, verificação pura que recebe o tipo da resposta | D30 |
| Ciclos de `ask` | D33 |
| Políticas: tool e regras válidas, condições puras, procedência de um lugar do tipo certo; chamada com argumentos que quebram um `require`; agente com tool negada a agentes | D36 |
| Regras de `respond` / `return` | D19 |
| Com `calyx check --tools`: a declaração de cada tool contra as anotações do servidor MCP dela (seção 11.2) | D2, D34 |

Mensagens de erro estruturadas, com **esperado**, **observado** e **local**, para que um agente de IA consiga corrigir sozinho.

---

## 11. Ferramentas

| Comando | Função |
|---|---|
| `calyx check` | Verifica o programa (meta: até 1 s), sem gerar código. Com `--tools`, sobe o servidor MCP de cada tool (do `calyx.toml`) e confere a declaração contra o que ele diz (seção 11.2) |
| `calyx build` | Gera um executável autocontido para um grafo: `calyx build arquivo.clyx [-o nome] [--graph g]`. É uma cópia do próprio `calyx` com o programa e o `calyx.toml` dentro (D35); não precisa de compilador C, nem de Calyx onde roda. Os parâmetros do grafo viram opções (`./nome --param valor`), e `./nome resume <id>`, `replay` e `runs` funcionam como no `calyx` |
| `calyx run` | Executa um grafo: `calyx run arquivo.clyx --param valor` (listas e registros em JSON, ou `@arquivo.json`). Chamadas independentes rodam em paralelo; `--deterministic` roda uma por vez; `--budget` troca o orçamento |
| `calyx eval` | Roda os `eval`s do programa e dá a nota de cada resposta (seção 4.12): `calyx eval arquivo.clyx [--eval nome] [--models m1,m2] [--min 0.9] [--json] [--fake-models]` |
| `calyx fmt` | Formata o código |
| `calyx resume` | Continua uma execução interrompida ou que falhou: `calyx resume <id>`. Chamadas já no diário não são feitas (nem pagas) de novo. `--budget` aumenta um orçamento esgotado; `--uncertain done\|done=<resposta>\|retry\|failed` diz o que aconteceu com chamadas `write once` de resultado incerto |
| `calyx replay` | Reexecuta a partir de um diário, sem chamar modelos nem tools: `calyx replay <id>` |
| `calyx runs` | Lista as execuções, com estado (`finished`, `failed`, `interrupted`, `waiting`), chamadas e retomadas |
| `calyx prune --older-than DIAS` | Apaga as execuções terminadas (`finished`, `failed`) há mais de DIAS dias e, no PostgreSQL, os blobs que só elas usavam; as que esperam, foram interrompidas ou rodam ficam. `--dry-run` só lista |
| `calyx deliver` | Entrega uma mensagem a uma execução que espera num `receive`: `calyx deliver <id> Approval Approved` |
| `calyx tick` | Retoma as execuções que receberam mensagem ou cujo prazo venceu; para rodar num agendador (cron) |
| `calyx trace` | Mostra o grafo realizado, custos e latências por nó |

### 11.1 Configuração do projeto (`calyx.toml`)

Procurado no diretório do programa e nos diretórios acima. O programa fixa o identificador do modelo (D23); a configuração só diz **para onde** mandar cada chamada.

```toml
[providers.nvidia]                       # API no formato da OpenAI
url = "https://integrate.api.nvidia.com/v1"
key_env = "NVIDIA_API_KEY"               # a chave vem do ambiente, nunca do arquivo
models = ["meta/", "nvidia/"]            # prefixos dos identificadores que este provedor atende

[tools.web_search]                       # servidor MCP que implementa a tool
command = ["python3", "tools/search.py"] # relativo ao calyx.toml
name = "search"                          # opcional: nome da tool no servidor
```

Um servidor MCP **remoto** (transporte Streamable HTTP) entra com `url` no lugar de `command`:

```toml
[tools.list_commits]
url = "https://api.githubcopilot.com/mcp/"
token_env = "GITHUB_PERSONAL_ACCESS_TOKEN"            # vai como `Authorization: Bearer ...`
headers_env = { "X-MCP-Toolsets" = "GITHUB_TOOLSETS" }  # outros cabeçalhos, valores do ambiente
```

Como as chaves dos modelos, tokens e cabeçalhos nunca ficam no arquivo: ele diz o nome da variável de ambiente. Uma variável que falta para a execução com um erro de configuração; um servidor que recusa as credenciais (HTTP 401/403) é a falha `Auth`.

Um servidor remoto que pede **OAuth** (como a especificação de autorização do MCP define) entra com `oauth = true`, no lugar de `token_env`:

```toml
[tools.issues]
url = "https://mcp.exemplo.com/mcp"
oauth = true          # ou { client_id = "...", client_secret_env = "VAR", scopes = ["issues:read"] }
```

`calyx login issues` faz uma vez a parte que precisa de uma pessoa. Descobre o servidor de autorização (o 401 do servidor MCP aponta os metadados do recurso, RFC 9728; senão, os endereços `.well-known` da origem; depois os metadados do servidor de autorização, RFC 8414 ou OpenID Connect), registra a Calyx como cliente público (RFC 7591) se não houver `client_id`, e abre o navegador no endereço de autorização, com PKCE (S256, obrigatório), um `state` aleatório e o servidor como `resource` (RFC 8707). A pessoa aprova; o navegador volta para um ouvinte em `127.0.0.1` com o código, trocado pelos tokens. Endpoints que recebem códigos e tokens têm de ser HTTPS (menos `localhost`). Os tokens ficam em `~/.calyx/oauth/` (ou `CALYX_OAUTH_DIR`), um arquivo por URL de servidor, legível só pelo dono; tools no mesmo `url` dividem um login. Depois, as execuções usam o token de acesso e, quando ele vence ou o servidor o recusa (401), pedem outro com o token de renovação, sem ninguém na frente (um `worker` segue rodando), e guardam o novo par: um token de renovação que gira não é gasto duas vezes, porque a renovação toma uma trava no arquivo. Sem login, ou com o login revogado, a execução para com um erro que diz para rodar `calyx login` de novo. `calyx logout issues` esquece os tokens. Com várias máquinas, cada uma faz o seu login.

Preços (para `budget`), em USD por milhão de tokens:

```toml
[prices."gemini-3.5-flash-lite"]   # valores ilustrativos: use os da tabela do provedor
input = 0.10
output = 0.40
```

Sem preço para um modelo, as chamadas dele não contam no orçamento, e o runtime avisa.

Telemetria (`[telemetry]`): seção 11.3.

Provedores embutidos: `gemini-*` / `gemma-*` (`GEMINI_API_KEY`), `gpt-*` / `o1*` / `o3*` / `o4*` (`OPENAI_API_KEY`), `nvidia/*` (`NVIDIA_API_KEY`). Identificadores que começam com `fake` (e a opção `--fake-models`) usam um modelo falso, sem rede, que responde no formato do tipo do prompt.

### 11.2 Como o runtime chama modelos e tools

- **Modelo:** o prompt é preenchido com os argumentos (texto como está; listas, um item por linha; registros, em JSON). Se o prompt não devolve `Text`, o tipo de saída vira um **JSON Schema** enviado junto, e a resposta é decodificada nesse tipo.
- **A resposta é conferida contra o tipo** (tipos, campos obrigatórios, valores permitidos, `max` de listas, variantes). Modelos nem sempre respeitam o esquema que recebem; uma resposta fora do tipo conta como erro temporário e o modelo é chamado de novo.
- **Variantes:** um tipo só com variantes sem campos (`Optimist | Skeptic`) vira um texto com um dos nomes; um tipo com campos vira um objeto com `kind` e os campos daquela variante, com uma alternativa por variante no esquema (`anyOf`).
- **Novas tentativas:** erros temporários (`Timeout`, `RateLimit`, `Unavailable`, `Network`) de modelos são repetidos até 4 tentativas, esperando 1 s, 2 s e 4 s (o dobro para `RateLimit`), ou mais, se o provedor pedir (cabeçalho `Retry-After` ou "retry in N s" na mensagem, até 60 s). Tools repetem os erros listados em `retry_on`; tools `write` com `idempotency_key` repetem também os temporários; `write once` nunca repete sozinha: depois de `Timeout`, `Unavailable` ou `Network` aplica `on_uncertain` (D2).
- **Sandboxes:** o parâmetro emprestado recebe o caminho da cópia. O pedido ao I/O leva `"borrows": [{"param", "mode", "path"}]`; o I/O segura a trava da sandbox e tira os snapshots.
- **Contrato com a tool (MCP):** a chave de idempotência e as precondições vão no `_meta` da chamada `tools/call`, como `calyx/idempotency_key` (texto) e `calyx/requires` (lista de árvores: `{"state": campo}`, `{"value": v}`, `{"op", "l", "r"}` ou `{"op", "v"}`; os operadores são `== != < <= > >= + - * / and or in` e `not`, e `in` pergunta se `l` é um item de uma lista, uma parte de um texto ou uma chave de um mapa `r`). Uma tool cujas precondições não valem responde com erro (`isError`) e texto começando com `PreconditionFailed:`, sem ter feito nada. Um servidor na frente de outro serviço repassa os erros temporários dele com o texto do erro começando com `Timeout:`, `Unavailable:`, `RateLimit:` ou `Network:`: o runtime trata como se o próprio servidor tivesse demorado ou caído (repete leituras e escritas com chave; numa `write once`, aplica o `on_uncertain`, porque a chamada pode ter acontecido). `examples/tools/fake_store.py` implementa o contrato.
- **A declaração contra as anotações do servidor.** Servidores MCP podem descrever cada tool com `annotations` (`readOnlyHint`, `idempotentHint`, `destructiveHint`). São dicas, e não dizem nada sobre chaves nem sobre o que fazer com um resultado incerto, então não substituem a declaração; mas podem contradizê-la. Na primeira chamada de cada tool, o runtime compara, e `calyx check --tools` faz o mesmo sem rodar:
  - `W0701`: tool declarada `read` que o servidor não diz ser somente leitura. Leituras são repetidas e reexecutadas à vontade.
  - `W0702`: `write` sem chave que o servidor não diz ser idempotente. O runtime a repete depois de falhas.
  - `W0703`: `write` com chave numa tool cujo servidor diz `idempotencyKeyHint: false` (e não diz que ela é idempotente). Essa anotação ainda não existe no MCP: é a proposta em [`docs/mcp/idempotency-key-hint.md`](../mcp/idempotency-key-hint.md). Sem ela (o caso de hoje), nada é julgado.
  - `--probe` (só no `check --tools`): testa de verdade cada `write` com chave que tenha `[tools.<nome>.probe]` no `calyx.toml` (uma tool de preparação opcional, os argumentos, e uma tool de leitura que conta os efeitos). São duas chamadas com a mesma chave e uma contagem: `E0704` se contar mais de um efeito, seja o que for que o servidor diga; `E0705` se o teste não conseguir rodar ou contar. Faz escritas reais: só contra o ambiente de teste do serviço. Exemplo em `bench/stripe/calyx.toml`.
  - `E0701`–`E0703` (só no `check --tools`): tool sem servidor no `calyx.toml`, servidor que não sobe, servidor sem a tool.
  Só são julgadas as tools cujo servidor manda anotações: sem elas, os padrões do MCP (não é leitura, não é idempotente) marcariam toda leitura de um servidor que simplesmente não diz nada. As anotações atuais do MCP não dizem se o serviço respeita a chave de idempotência: uma `write` com chave num serviço que a ignora só recebe aviso se o servidor mandar a anotação proposta `idempotencyKeyHint`.
- **Servidores MCP remotos (`url`):** cada pedido é um POST que aceita a resposta em JSON ou como um fluxo de eventos (SSE), como o transporte Streamable HTTP do MCP define; eventos que não são a resposta (notificações, pedidos do servidor) são ignorados. O id de sessão que o servidor dá no `initialize` (`Mcp-Session-Id`) e a versão combinada (`MCP-Protocol-Version`) vão em todo pedido seguinte; uma sessão que o servidor esqueceu (HTTP 404) é iniciada de novo, uma vez, e o pedido reenviado; no fim, a sessão é encerrada (`DELETE`). Cada chamada é um pedido HTTP, então várias ao mesmo servidor correm juntas. Os erros viram os tipos que o runtime já trata: 429 é `RateLimit` (com o `Retry-After`), 5xx é `Unavailable`, tempo esgotado é `Timeout` e conexão perdida é `Network` (repetidos, ou `on_uncertain` numa `write once`, pois a chamada pode ter acontecido). Conferido contra o SDK oficial do MCP em Python (1.30), nos dois formatos de resposta. Com `oauth`, o token vem do `calyx login` e é renovado sozinho (acima).
- **Servidores MCP:** um processo por comando do `calyx.toml`, iniciado na primeira chamada e mantido até o fim da execução. Várias chamadas ao mesmo servidor ficam em andamento ao mesmo tempo, como o protocolo permite: cada pedido tem seu id, e uma thread entrega cada resposta a quem a pediu. Só a escrita de cada pedido no stdin do servidor é uma de cada vez. (Antes, as chamadas a um servidor iam em série: duas escritas independentes levavam o dobro, E5.)
- **Saída de tools:** com `-> Text`, o texto do servidor, cortado em `max_output` (D16). Com outro tipo (um record, uma lista, um número...), o runtime lê a resposta inteira (o `structuredContent`, ou o texto como JSON), **guarda só os campos que o tipo declara**, em todos os níveis, confere o resultado contra o tipo (um campo declarado que falta é a falha `Decode`), e só então aplica `max_output` ao que sobrou (4 bytes de JSON por token): tira os últimos itens das listas mais longas e, se ainda for preciso, corta a segunda metade dos textos mais longos, sem nunca deixar um JSON pela metade. É esse valor que o diário guarda e que um agente vê como observação. No exemplo `examples/github/repo_agent.clyx`, as respostas do servidor do GitHub (16 mil caracteres só para uma versão, quase tudo metadado) caem para os campos que o agente usa, e a entrada do modelo, de 9.241 para 946 tokens. Uma tool que retorna `Unit` não é conferida.
- **Programas como servidores MCP (`calyx serve`).** `calyx serve <arquivo.clyx>` serve o programa por MCP (stdio), no diretório do programa: cada `graph` é uma tool, com o esquema dos parâmetros. As anotações saem do programa: `readOnlyHint: true` se nenhum passo do grafo escreve (efeitos `pure`, `llm`, `read`); senão `idempotencyKeyHint: true` (a anotação proposta em [`docs/mcp/`](../mcp/idempotency-key-hint.md)). Uma chamada com chave (`idempotencyKey`, ou `calyx/idempotency_key` no `_meta`) fica presa a uma execução, gravada em `.calyx/serve/keys.json` antes de a execução passar do primeiro passo: a mesma chave com os mesmos argumentos devolve a resposta gravada (`_meta` `calyx/replayed`), ou retoma a execução se ela não terminou (queda, falha); com outros argumentos, erro `IdempotencyConflict`. Sem chave, cada chamada é uma execução nova. Uma execução que espera (`receive`) responde com o texto da espera, sem erro.
- **Por HTTP, com quem pode chamar o quê (`calyx serve <arquivo> --http 127.0.0.1:8080`).** O mesmo servidor, no transporte Streamable HTTP (`POST /mcp`, respostas em JSON, sessão dada no `initialize`), para os chamadores declarados no `calyx.toml`:

  ```toml
  [serve.callers.suporte]
  token_env = "CALYX_TOKEN_SUPORTE"   # Authorization: Bearer <token>, de 16 caracteres ou mais
  graphs = ["consulta", "pagar"]      # ou ["*"]

  [serve.callers.painel]
  token_env = "CALYX_TOKEN_PAINEL"
  graphs = ["consulta"]
  sandboxes = ["/srv/repos"]          # diretórios que ele pode emprestar como `Sandbox`

  [serve]
  tls_cert = "tls/fullchain.pem"      # com os dois, HTTPS
  tls_key = "tls/privkey.pem"
  ```

  Sem `[serve.callers]`, ou com um token que falta no ambiente, o servidor não sobe. Um pedido sem token conhecido recebe 401; o `tools/list` mostra a cada chamador só os seus grafos, e a chamada de outro é recusada (`Forbidden`), sem rodar nada. As chaves de idempotência são por chamador: um não pega a resposta de outro mandando a mesma chave. Uma sessão é de quem a abriu. Um chamador só empresta como `Sandbox` um diretório dentro dos que o seu `sandboxes` lista (relativos ao `calyx.toml`; o caminho é resolvido antes, então `..` e links não saem dele); sem `sandboxes`, nenhum, e a chamada é recusada (`Forbidden`) sem rodar nada. Os outros argumentos vão como JSON, então um texto como `"@/etc/arquivo"` nunca é lido como um arquivo do servidor (o `@arquivo` é só da linha de comando). Pelo stdio, quem chama é quem iniciou o servidor, e pode emprestar qualquer diretório. Um pedido com cabeçalho `Origin` fora de `[serve] allowed_origins` recebe 403, para que uma página aberta no navegador de alguém não possa usar o servidor. Cada chamada fica no stderr (`calyx serve: suporte calls pagar`). Com `tls_cert` e `tls_key` no `[serve]` (arquivos PEM, relativos ao `calyx.toml`: a cadeia do certificado e a chave privada), o servidor fala HTTPS (TLS 1.2 e 1.3, com rustls), e um cliente que não completa o handshake (HTTP simples, um certificado em que não confia) é fechado antes de qualquer leitura; os arquivos são lidos quando o servidor sobe. Sem eles, é HTTP simples: o padrão é ouvir em `127.0.0.1`, e em outro endereço o servidor avisa ao subir que os tokens atravessariam a rede em texto claro. Conferido com o cliente do SDK oficial do MCP em Python (1.30) e com o próprio cliente da Calyx (`url` no `calyx.toml`).
- **Falha:** se um passo falha depois das tentativas, a execução para com o grafo, o passo e o motivo, a menos que um `try` a capture (D11).

### 11.3 Observabilidade (OpenTelemetry)

Desligada até ser configurada. A execução manda traces e métricas no formato do OpenTelemetry (OTLP por HTTP, em JSON) para qualquer coletor ou serviço que o aceite: o OpenTelemetry Collector, Jaeger, Grafana Tempo, Honeycomb, Datadog e outros.

```toml
[telemetry]
endpoint = "http://localhost:4318"     # ou OTEL_EXPORTER_OTLP_ENDPOINT
service_name = "atendimento"           # ou OTEL_SERVICE_NAME (padrão: calyx)
headers_env = { "x-honeycomb-team" = "HONEYCOMB_API_KEY" }   # o valor vem do ambiente
file = "telemetria.jsonl"              # ou CALYX_TELEMETRY_FILE: as mesmas requisições, uma por linha
```

As variáveis padrão do OpenTelemetry valem e ganham do arquivo: `OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT`, `OTEL_EXPORTER_OTLP_METRICS_ENDPOINT`, `OTEL_EXPORTER_OTLP_HEADERS` (`k=v,k2=v2`), `OTEL_SERVICE_NAME`, `OTEL_RESOURCE_ATTRIBUTES`; `OTEL_SDK_DISABLED=true` desliga tudo. O arquivo tem o formato que o receptor `otlpjsonfile` do Collector lê.

**Traces.** Um trace por execução, com o id derivado do id da execução: uma execução retomada (outro processo, talvez outra máquina, dias depois de um `receive`) continua o mesmo trace. Cada processo acrescenta um span raiz `run <grafo>` (atributos `calyx.run.id`, `calyx.graph`, `calyx.run.mode`, `calyx.run.status`: `finished`, `waiting` ou `failed`) e, abaixo dele, um span por **tentativa** de cada chamada:

- `chat <modelo>`: `gen_ai.request.model`, `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`, `calyx.prompt`, `calyx.cost_usd`;
- `execute_tool <tool>`: `gen_ai.tool.name`, `calyx.output.truncated`;
- `entity <Entidade>.<Handler>`;
- em todos: `calyx.call.key` (a chave do diário), `calyx.call.node`, `calyx.call.effect`, `calyx.call.attempt` e, numa falha, `error.type` e a mensagem.

Chamadas tiradas do diário não viram spans (não foram feitas). Chamadas recusadas por uma política (`policy.denied`, com a regra) e escritas `write once` de resultado incerto (`write.uncertain`, com o que foi feito: refeita, tomada como feita, pausada) são eventos do span raiz.

**Métricas** (somas delta, então processos curtos se somam): `calyx.calls` (por tipo, nome e resultado: `ok`, `error` ou `journal`), `calyx.call.duration` (histograma, ms), `calyx.tokens` (por modelo, entrada e saída), `calyx.cost` (USD, por modelo), `calyx.policy.denials` (por tool), `calyx.writes.uncertain` e `calyx.runs` (por grafo, modo e situação).

**O que não sai:** nada que o programa lê ou escreve. Nem prompts, nem argumentos, nem respostas: só nomes, chaves, tempos, tamanhos e erros. O envio é feito por uma thread, a cada segundo e no fim; um coletor fora do ar nunca para uma execução (um aviso no stderr).

Para ver localmente, com o Jaeger: `docker run -p 16686:16686 -p 4318:4318 jaegertracing/all-in-one`, `export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4318` e abra `http://localhost:16686`.

## 12. Implementação (D10)

- **Compilador em Rust.** O verificador é compilado também como biblioteca estática com interface C e ligado ao runtime: **um verificador só**.
- **Runtime em C**, emitido junto com o programa num único arquivo C.
- Nós compilados como segmentos de uma máquina de estados, **sem pilha de chamadas do C**.
- Afinidade no lugar de coletor de lixo; contador de referências só no que é compartilhado.
- Um interpretador pequeno no runtime executa grafos gerados por LLM depois de verificados. Ele já existe (M2): hoje executa todos os programas, a partir da representação intermediária em JSON (`calyx check --ir-json`).
- O que C faz mal fica numa camada em Rust ligada ao runtime: HTTPS, JSON das APIs de modelo e o cliente MCP. O interpretador continua dono das políticas (novas tentativas, timeouts por efeito, decodificação das respostas).
- O mesmo binário roda em uma thread (determinístico), várias threads, ou várias máquinas, sempre com o mesmo resultado.

## 13. Fora da v1

- Políticas de roteamento além de `cheapest_that_passes` (D30).
- Sandboxes em várias máquinas (hoje são diretórios de uma máquina; D6).
- Provas opcionais sobre grafos.
- Execução especulativa e *hedging* entre provedores.
- Edição arbitrária do grafo durante a execução (D4, nível 4).
